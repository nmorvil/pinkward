// The mock server: answers the routes of the API from the snapshot in `src/mock/`, with the contract's parameters.
// MOCK: the snapshot has one period. The 7- and 14-day periods scale the games and shift the percentiles by a stable
// amount so that period comparisons (the home prototype's movers) show a change; a champion filter scales the games
// and moves the percentiles by a stable amount too. Ratings are computed like `src/ratings.rs` does, from the weights
// of `mock/ratings.json` (the shape of `GET /api/ratings`) and the snapshot's percentiles.
import { Effect, Layer } from "effect"
import { fold } from "../i18n/index.ts"
import { Api } from "./api.ts"
import { HttpError } from "./errors.ts"
import type {
  ApiChampionMetrics,
  ApiMetric,
  ApiMetricStat,
  ApiPlayer,
  ApiPlayerDetail,
  ApiRankPoint,
  ApiRating,
  ApiRatingInfo,
  PlayersPage
} from "./schema.ts"

const files = import.meta.glob<unknown>("../mock/**/*.json", { import: "default" })

const read = async <T>(file: string): Promise<T> => {
  const load = files[`../mock/${file}.json`]
  if (load === undefined) throw new HttpError({ url: file, status: 404 })
  return (await load()) as T
}

const TIERS = ["CHALLENGER", "GRANDMASTER", "MASTER", "DIAMOND", "EMERALD", "PLATINUM", "GOLD"]
const rankScore = (p: ApiPlayer) => (TIERS.length - TIERS.indexOf(p.tier ?? "")) * 100000 + (p.league_points ?? 0)

// ---- Ratings: the real computation (`src/ratings.rs`) on the snapshot's percentiles ----------------------------

/** A role's weights as `GET /api/ratings` gives them: its own table, else the common one. */
const weightsOf = (info: ApiRatingInfo, role: string) => info.weights.roles[role] ?? info.weights.common

/** Weighted mean of the percentiles, pulled towards 50 by `games` (`rating_shrink_games` = 5); null under half the weight. */
const scoreOf = (
  weights: Readonly<Record<string, number>>,
  pct: (metric: string) => number | null,
  games: number
): { readonly score: number; readonly coverage: number } | null => {
  let total = 0
  let have = 0
  let sum = 0
  for (const [metric, w] of Object.entries(weights)) {
    total += w
    const v = pct(metric)
    if (v === null) continue
    have += w
    sum += w * v
  }
  if (total === 0 || have < total / 2) return null
  const raw = sum / have
  return { score: Math.round(((games * raw + 5 * 50) / (games + 5)) * 10) / 10, coverage: have / total }
}

/** MOCK: a champion's percentile of a metric is the role's, moved by a stable amount. */
const onChampion = (champion: string, metric: string, pct: number) =>
  Math.round(Math.min(100, Math.max(0, pct + wobble(champion + metric) * 18)) * 10) / 10

const MIN_RATED_GAMES = 3

type MockPlayer = ApiPlayerDetail & { readonly mock_metrics_by_role: ReadonlyArray<ApiMetricStat> }

const infos = () => read<ReadonlyArray<ApiRatingInfo>>("ratings")

const playersPage = async (q: URLSearchParams): Promise<PlayersPage> => {
  const raw = (await read<PlayersPage>("players")).players
  const period = q.get("period") ?? "30"
  const all = period === "30" || period === ""
    ? raw
    : raw.map((p): ApiPlayer => {
      const share = period === "7" ? 0.3 : 0.6
      const shift = wobble(p.puuid + period) * (period === "7" ? 6 : 3)
      const percentiles = Object.fromEntries(
        Object.entries(p.percentiles).map(([m, v]) => [
          m,
          Math.round(Math.min(100, Math.max(0, v + shift)) * 10) / 10
        ])
      )
      return { ...p, games: Math.max(1, Math.round(p.games * share)), percentiles }
    })
  const rated = await infos()
  const role = q.get("role") ?? ""
  const text = fold(q.get("q") ?? "")
  const champion = q.get("champion") ?? ""
  const sort = q.get("sort") || (champion === "" ? "lp" : "rating")
  const sign = q.get("dir") === "asc" ? 1 : -1
  const tracked = (q.get("tracked") ?? "") !== ""
  // `tier=MASTER,DIAMOND_I` and the league points bounds, as the API reads them.
  const tiers = (q.get("tier") ?? "").toUpperCase().split(",").filter((x) => x !== "")
  const lpMin = q.get("lp_min") || undefined
  const lpMax = q.get("lp_max") || undefined
  const ranked = (p: ApiPlayer) =>
    (tiers.length === 0 || tiers.includes(p.tier ?? "") || tiers.includes(`${p.tier}_${p.rank}`)) &&
    (lpMin === undefined || (p.league_points ?? -1) >= Number(lpMin)) &&
    (lpMax === undefined || (p.league_points !== null && p.league_points <= Number(lpMax)))
  const ids = q.has("ids") ? new Set((q.get("ids") ?? "").split(",").filter((x) => x !== "")) : null
  const withRatings = all.map((p): ApiPlayer => ({
    ...p,
    ratings: Object.fromEntries(
      rated.flatMap((i) => {
        const s = scoreOf(weightsOf(i, p.main_role ?? ""), (m) => p.percentiles[m] ?? null, p.games)
        return s === null ? [] : [[i.rating, s.score] as const]
      })
    )
  }))
  const ratingName = sort.startsWith("rating:")
    ? sort.slice(7)
    : (rated.find((i) => i.rating === "overall") ?? rated[0])?.rating ?? ""
  // The champion filter keeps the players rated on it, with the games and the role, and sorts by that rating.
  const onIt = champion === ""
    ? withRatings
    : (await Promise.all(withRatings.map(async (p) => {
      const d = await read<MockPlayer>(`player/${p.puuid}`)
      const c = d.champions.find((x) => x.champion_name.toLowerCase() === champion.toLowerCase())
      const info = rated.find((i) => i.rating === ratingName)
      if (c === undefined || c.games < MIN_RATED_GAMES || info === undefined) return []
      const s = scoreOf(weightsOf(info, p.main_role ?? ""), (m) => {
        const v = p.percentiles[m]
        return v === undefined ? null : onChampion(c.champion_name, m, v)
      }, c.games)
      return s === null
        ? []
        : [{ ...p, champion_rating: s.score, champion_games: c.games, champion_role: p.main_role ?? "" }]
    }))).flat()
  const key = (p: ApiPlayer): number | null =>
    sort === "lp"
      ? rankScore(p)
      : sort === "games"
      ? p.games
      : sort === "winrate"
      ? p.winrate
      : sort === "rating" || sort.startsWith("rating:")
      ? (champion === "" ? p.ratings?.[ratingName] : p.champion_rating) ?? null
      : (p.percentiles[sort] ?? null)
  const found = onIt.filter((p) =>
    (role === "" || (champion === "" ? p.main_role : p.champion_role) === role) && (!tracked || p.tracked) &&
    ranked(p) &&
    (ids === null || ids.has(p.puuid)) &&
    (text === "" || fold(p.riot_id).includes(text))
  ).sort((a, b) => {
    const x = key(a)
    const y = key(b)
    return x === y ? 0 : x === null ? 1 : y === null ? -1 : (x - y) * sign
  })
  const offset = Number(q.get("offset") ?? 0)
  return { total: found.length, players: found.slice(offset, offset + Number(q.get("limit") ?? 50)) }
}

// A stable pseudo-random number in [-1, 1] from a string.
const wobble = (s: string) => {
  let x = 0
  for (let i = 0; i < s.length; i++) x = (x * 31 + s.charCodeAt(i)) | 0
  return (((x >>> 0) % 2001) / 1000) - 1
}

/** `ratings`: all champions, then one row per rated champion, for every rating, like the real sheet. */
const ratingsOf = (
  d: ApiPlayerDetail,
  role: string,
  stats: ReadonlyArray<ApiMetricStat>,
  rated: ReadonlyArray<ApiRatingInfo>
): ReadonlyArray<ApiRating> => {
  const base = new Map(stats.map((m) => [m.metric, m.percentile]))
  return rated.flatMap((i) => {
    const w = weightsOf(i, role)
    const all = scoreOf(w, (m) => base.get(m) ?? null, d.games)
    return [
      ...(all === null ? [] : [{ rating: i.rating, champion: null, games: d.games, ...all }]),
      ...d.champions.filter((c) => c.games >= MIN_RATED_GAMES).flatMap((c) => {
        const s = scoreOf(w, (m) => {
          const v = base.get(m)
          return v === undefined || v === null ? null : onChampion(c.champion_name, m, v)
        }, c.games)
        return s === null ? [] : [{ rating: i.rating, champion: c.champion_name, games: c.games, ...s }]
      })
    ]
  })
}

/** `champion_metrics`: the flagship match metrics of each champion played enough, like the real sheet. */
const championMetrics = (
  d: ApiPlayerDetail,
  stats: ReadonlyArray<ApiMetricStat>,
  catalog: ReadonlyArray<ApiMetric>
): ReadonlyArray<ApiChampionMetrics> => {
  const flagship = catalog.filter((m) => m.featured && m.grain === "match")
  return [...d.champions].filter((c) => c.games >= MIN_RATED_GAMES).sort((a, b) => b.games - a.games).map((c) => ({
    champion: c.champion_name,
    games: c.games,
    metrics: Object.fromEntries(flagship.flatMap((m) => {
      const v = stats.find((s) => s.metric === m.metric)?.percentile
      return v === undefined || v === null ? [] : [[m.metric, onChampion(c.champion_name, m.metric, v)] as const]
    }))
  }))
}

type MockDetail = MockPlayer

const detail = async (puuid: string, q: URLSearchParams): Promise<ApiPlayerDetail> => {
  const { mock_metrics_by_role, ...d } = await read<MockDetail>(`player/${puuid}`)
  const role = q.get("role") || d.main_role || ""
  const champion = q.get("champion") ?? ""
  const share = champion === "" ? 1 : (d.champions.find((c) => c.champion_name === champion)?.games ?? 0) / d.games
  const ofRole = mock_metrics_by_role.filter((m) => m.role === role)
  const metrics = ofRole.map((m): ApiMetricStat =>
    champion === "" ? m : {
      ...m,
      games: Math.max(1, Math.round(m.games * share)),
      percentile: m.percentile === null ? null : onChampion(champion, m.metric, m.percentile)
    }
  )
  return {
    ...d,
    role,
    champion: champion === "" ? null : champion,
    metrics,
    ratings: ratingsOf(d, role, ofRole, await infos()),
    champion_metrics: champion === ""
      ? championMetrics(d, ofRole, await read<ReadonlyArray<ApiMetric>>("metrics"))
      : [],
    recent_games: champion === "" ? d.recent_games : d.recent_games.filter((g) => g.champion_name === champion)
  }
}

/** `/api/champions`: the champions of the snapshot's players (in the main role asked), most played first. */
const championsPlayed = async (q: URLSearchParams) => {
  const role = q.get("role") ?? ""
  const all = (await read<PlayersPage>("players")).players.filter((p) => role === "" || p.main_role === role)
  const games = new Map<number, { champion_id: number; champion_name: string; games: number }>()
  for (const p of all) {
    for (const c of (await read<MockPlayer>(`player/${p.puuid}`)).champions) {
      const g = games.get(c.champion_id) ?? { champion_id: c.champion_id, champion_name: c.champion_name, games: 0 }
      games.set(c.champion_id, { ...g, games: g.games + c.games })
    }
  }
  return [...games.values()].sort((a, b) => b.games - a.games || a.champion_name.localeCompare(b.champion_name))
}

const LADDER_TIERS = [
  "IRON",
  "BRONZE",
  "SILVER",
  "GOLD",
  "PLATINUM",
  "EMERALD",
  "DIAMOND",
  "MASTER",
  "GRANDMASTER",
  "CHALLENGER"
] as const

/** The old snapshot has only raw rank entries: add the continuous ladder and the last reading. */
const ladderOf = (r: Pick<ApiRankPoint, "tier" | "rank" | "league_points">) => {
  const tier = Math.max(0, LADDER_TIERS.indexOf(r.tier as (typeof LADDER_TIERS)[number]))
  const apex = r.tier === "MASTER" || r.tier === "GRANDMASTER" || r.tier === "CHALLENGER"
  const base = apex ? 2800 : tier * 400
  const division = apex ? 0 : (4 - ({ I: 1, II: 2, III: 3, IV: 4 }[r.rank] ?? 4)) * 100
  return base + division + r.league_points
}

// ---- The player plane (binary columns, 120,000 synthetic players) ---------------------------------
// Deterministic and typed-array only: no object per player, so the whole plane is ready in a few tens of ms.
// The 20 snapshot players come first (ids 1..20), so hovering them shows their real mock name and clicking any
// player opens one of the snapshot sheets (the fake puuid route maps the other ids onto them).

const PLANE_N = 120000
const PLANE_VERSION = "mock-plane-1"
const MOCK_PERIOD = "30"
const ROLE_CODES: Readonly<Record<string, number>> = { TOP: 0, JUNGLE: 1, MIDDLE: 2, BOTTOM: 3, UTILITY: 4 }
const TIER_CODES: Readonly<Record<string, number>> = {
  IRON: 0,
  BRONZE: 1,
  SILVER: 2,
  GOLD: 3,
  PLATINUM: 4,
  EMERALD: 5,
  DIAMOND: 6,
  MASTER: 7,
  GRANDMASTER: 8,
  CHALLENGER: 9
}
const ADJECTIVES =
  "Swift Calm Bold Keen Bright Dark Deep Fierce Gentle Golden Hidden Ivory Jade Lucky Mellow Noble Proud Quiet Rapid Silver Solar Stormy Tiny Vivid Wild Zany Amber Azure Brave Copper Crimson Dusty Easy Frosty Grassy Hazy Iron Jolly Kind Lunar Misty Neon Opal Pale Regal Rustic Sage Tidy Umber Velvet Warm Yellow Zesty"
    .split(" ")
const NOUNS =
  "Acorn Beacon Breeze Cinder Cricket Daisy Dune Ember Falcon Fern Flint Fox Garden Gnome Harbor Hazel Kettle Lark Lantern Leaf Meadow Moon Moss Otter Pebble Pine Prism Quail Raven Reed Ridge Robin Sage Shadow Shell Sparrow Starling Stone Thistle Tiger Topaz Vale Whisker Willow Wren"
    .split(" ")
const TIER_WEIGHTS = [50, 100, 150, 180, 160, 140, 110, 55, 12, 3] as const

const hashString = (s: string) => {
  let h = 2166136261
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619)
  return h >>> 0
}

const mix32 = (x: number) => {
  x = Math.imul(x ^ (x >>> 16), 0x7feb352d)
  x = Math.imul(x ^ (x >>> 15), 0x846ca68b)
  return (x ^ (x >>> 16)) >>> 0
}

const clampTenths = (v: number) => Math.min(1000, Math.max(0, Math.round(v)))
const clampU16 = (v: number) => Math.min(65535, Math.max(0, Math.round(v)))
let logistic: Uint16Array | null = null
/** `1000 / (1 + exp(-score))` at 0.001 score resolution, so a column does no exp per player. */
const logisticTable = () => {
  if (logistic !== null) return logistic
  logistic = new Uint16Array(24001)
  for (let i = 0; i < logistic.length; i++) {
    const score = i / 1000 - 12
    logistic[i] = clampTenths(1000 / (1 + Math.exp(-score)))
  }
  return logistic
}
const encode = (s: string) => new TextEncoder().encode(s)
const snapshotPromise = () => read<PlayersPage>("players").then((p) => p.players)

interface MockPlane {
  readonly roster: ArrayBuffer
  readonly names: () => ArrayBuffer
  readonly column: (metric: string) => ArrayBuffer
  readonly metrics: ReadonlySet<string>
}

const planeCache = new Map<number, Promise<MockPlane>>()

const buildPlane = async (periodDays: number): Promise<MockPlane> => {
  const snapshots = await snapshotPromise()
  const metrics = await read<ReadonlyArray<ApiMetric>>("metrics")
  const metricNames = new Set(metrics.map((m) => m.metric))
  const n = PLANE_N
  const snapCount = Math.min(snapshots.length, n)
  let rng = 0x5eed1234
  const next = () => {
    rng = (rng + 0x6d2b79f5) | 0
    let t = Math.imul(rng ^ (rng >>> 15), 1 | rng)
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t
    return (t ^ (t >>> 14)) >>> 0
  }

  const rosterBuf = new ArrayBuffer(16 + 11 * n)
  new Uint8Array(rosterBuf, 0, 4).set([0x50, 0x57, 0x50, 0x31]) // PWP1
  const dv = new DataView(rosterBuf)
  dv.setUint32(4, n, true)
  dv.setUint32(8, periodDays, true)
  dv.setUint32(12, 0, true)
  const ids = new Uint32Array(rosterBuf, 16, n)
  const lp = new Uint16Array(rosterBuf, 16 + 4 * n, n)
  const games = new Uint16Array(rosterBuf, 16 + 6 * n, n)
  const role = new Uint8Array(rosterBuf, 16 + 8 * n, n)
  const tier = new Uint8Array(rosterBuf, 16 + 9 * n, n)
  const flags = new Uint8Array(rosterBuf, 16 + 10 * n, n)
  const skills = new Float32Array(n)

  const tierRoll = new Uint8Array(1000)
  let at = 0
  let cumulative = 0
  for (let t = 0; t < TIER_WEIGHTS.length; t++) {
    cumulative += TIER_WEIGHTS[t]!
    for (; at < cumulative; at++) tierRoll[at] = t
  }
  tierRoll.fill(255, at)
  for (let i = 0; i < n; i++) {
    ids[i] = i + 1
    if (i < snapCount) {
      const p = snapshots[i]!
      role[i] = p.main_role === null ? 255 : ROLE_CODES[p.main_role] ?? 255
      tier[i] = p.tier === null ? 255 : TIER_CODES[p.tier] ?? 255
      lp[i] = clampU16(p.league_points ?? 0)
      games[i] = clampU16(p.games)
      flags[i] = p.tracked ? 1 : 0
      continue
    }
    role[i] = (i - snapCount) % 5
    const a = next()
    const b = next()
    const c = next()
    const u1 = (a & 0xffff) / 65536
    const u2 = (a >>> 16) / 65536
    skills[i] = (u1 + u2 - 1) * 2.4495
    const t = tierRoll[((b & 0xffff) * 1000 / 65536) | 0]!
    tier[i] = t
    const frac = (b >>> 16) / 65536
    lp[i] = t === 255
      ? 0
      : t >= 7
      ? clampU16(frac * (t === 9 ? 1400 : t === 8 ? 1100 : 700))
      : (frac * 100) | 0
    const gf = c / 4294967296
    games[i] = 1 + ((gf * gf * 420) | 0)
    flags[i] = 0
  }

  const column = (metric: string): ArrayBuffer => {
    const buf = new ArrayBuffer(16 + 2 * n)
    new Uint8Array(buf, 0, 4).set([0x50, 0x57, 0x4d, 0x31]) // PWM1
    const header = new DataView(buf)
    header.setUint32(4, n, true)
    header.setUint32(8, periodDays, true)
    header.setUint32(12, 0, true)
    const values = new Uint16Array(buf, 16, n)
    for (let i = 0; i < snapCount; i++) {
      const v = snapshots[i]!.percentiles[metric]
      values[i] = v === undefined ? 65535 : clampTenths(v * 10)
    }
    const metricSeed = hashString(metric)
    const seed2 = mix32(metricSeed ^ 0x9e3779b9)
    const table = logisticTable()
    for (let i = snapCount; i < n; i++) {
      const h1 = mix32(metricSeed ^ Math.imul(i, 0x9e3779b1))
      const h2 = mix32(seed2 ^ Math.imul(i + 1, 0x85ebca6b))
      const u1 = (h1 & 0xffff) / 65536
      const u2 = (h1 >>> 16) / 65536
      const u3 = (h2 & 0xffff) / 65536
      const noise = (u1 + u2 + u3 - 1.5) * 2
      const score = 0.9 * skills[i]! + 0.55 * noise
      const at = score <= -12 ? 0 : score >= 12 ? table.length - 1 : ((score + 12) * 1000) | 0
      const u4 = (h2 >>> 16) / 65536
      values[i] = u4 < 0.02 ? 65535 : table[at]!
    }
    return buf
  }

  const names = (): ArrayBuffer => {
    const maxName = 64
    const scratch = new Uint8Array(n * maxName)
    const offsets = new Uint32Array(n + 1)
    const adj = ADJECTIVES.map(encode)
    const noun = NOUNS.map(encode)
    const tag = encode("#MOCK")
    let pos = 0
    for (let i = 0; i < n; i++) {
      offsets[i] = pos
      if (i < snapCount) {
        const bytes = encode(snapshots[i]!.riot_id)
        scratch.set(bytes, pos)
        pos += bytes.length
        continue
      }
      const j = i - snapCount
      const a = adj[j % adj.length]!
      const b = noun[Math.floor(j / adj.length) % noun.length]!
      scratch.set(a, pos)
      pos += a.length
      scratch[pos++] = 32
      scratch.set(b, pos)
      pos += b.length
      scratch.set(tag, pos)
      pos += tag.length
    }
    offsets[n] = pos
    const buf = new ArrayBuffer(16 + 4 * (n + 1) + pos)
    new Uint8Array(buf, 0, 4).set([0x50, 0x57, 0x4e, 0x31]) // PWN1
    const header = new DataView(buf)
    header.setUint32(4, n, true)
    header.setUint32(8, periodDays, true)
    header.setUint32(12, pos, true)
    new Uint32Array(buf, 16, n + 1).set(offsets)
    new Uint8Array(buf, 16 + 4 * (n + 1), pos).set(scratch.subarray(0, pos))
    return buf
  }

  const columns = new Map<string, ArrayBuffer>()
  return {
    roster: rosterBuf,
    names,
    column: (metric) => {
      let hit = columns.get(metric)
      if (hit === undefined) {
        hit = column(metric)
        columns.set(metric, hit)
      }
      return hit
    },
    metrics: metricNames
  }
}

const mockPlane = (period: string) => {
  const days = Number(period) || Number(MOCK_PERIOD)
  let promise = planeCache.get(days)
  if (promise === undefined) {
    promise = buildPlane(days)
    planeCache.set(days, promise)
  }
  return promise
}

/** The binary plane routes, answering typed column buffers and their data version. */
export const mockBinary = async (
  path: string
): Promise<{ readonly version: string; readonly body: ArrayBuffer }> => {
  const [route = "", search = ""] = path.split("?")
  const q = new URLSearchParams(search)
  const plane = await mockPlane(q.get("period") ?? MOCK_PERIOD)
  if (route === "/api/plane") return { version: PLANE_VERSION, body: plane.roster }
  if (route === "/api/plane/metric") {
    const metric = q.get("metric") ?? ""
    if (!plane.metrics.has(metric)) throw new HttpError({ url: path, status: 404 })
    return { version: PLANE_VERSION, body: plane.column(metric) }
  }
  if (route === "/api/plane/names") return { version: PLANE_VERSION, body: plane.names() }
  throw new HttpError({ url: path, status: 404 })
}

/** `/api/players?…`, `/api/metrics`, `/api/categories`, `/api/players/{puuid}[/champions|duos|rank-history]?…`. */
export const mockFetch = async (path: string): Promise<unknown> => {
  const [route = "", search = ""] = path.split("?")
  const q = new URLSearchParams(search)
  const parts = route.replace(/^\/api\//, "").split("/")
  if (parts[0] === "metrics") return read("metrics")
  if (parts[0] === "categories") return read("categories")
  if (parts[0] === "ratings") return read("ratings")
  if (parts[0] === "champion-list") return read("champion-list")
  if (parts[0] === "champions") return championsPlayed(q)
  if (parts[0] === "plane") {
    if (parts[1] === "rows") {
      const ids = (q.get("puuids") ?? "").split(",").map((x) => x.trim()).filter((x) => x !== "")
      if (ids.length > 500) throw new HttpError({ url: path, status: 400 })
      const wanted = new Set(ids)
      const snapshots = await snapshotPromise()
      return { rows: snapshots.flatMap((p, i) => wanted.has(p.puuid) ? [i + 1] : []) }
    }
    if (parts[1] !== "puuid" || parts[2] === undefined) throw new HttpError({ url: path, status: 404 })
    const id = Number(parts[2])
    if (!Number.isInteger(id) || id < 1 || id > PLANE_N) throw new HttpError({ url: path, status: 404 })
    const snapshots = await snapshotPromise()
    const index = id <= snapshots.length ? id - 1 : (id - snapshots.length - 1) % snapshots.length
    return { puuid: snapshots[index]!.puuid }
  }
  if (parts[0] !== "players") throw new HttpError({ url: path, status: 404 })
  if (parts.length === 1) return playersPage(q)
  const puuid = decodeURIComponent(parts[1]!)
  if (parts[2] === "rank-history") {
    const rows = await read<ReadonlyArray<ApiRankPoint>>(`rank-history/${puuid}`)
    return rows.map((r) => ({ ...r, seen_until: r.seen_until ?? r.collected_at, ladder: r.ladder ?? ladderOf(r) }))
  }
  return parts[2] === undefined ? detail(puuid, q) : read(`${parts[2]}/${puuid}`)
}

/** Every answer carries this ETag: the snapshot never changes, so a kept answer is the answer (a 304). */
const ETAG = "mock"

const answer = <A>(url: string, read: () => Promise<A>) =>
  Effect.tryPromise<A, HttpError>({
    try: read,
    catch: (e) =>
      e instanceof HttpError ? new HttpError({ url, status: e.status }) : new HttpError({ url, status: 500 })
  })

/** The API answered from the snapshot (`?mock=1`): the kit, offline development, the end-to-end tests. */
export const ApiMock = Layer.succeed(Api, {
  get: (url, etag) =>
    etag === ETAG
      ? Effect.succeed(undefined)
      : Effect.map(answer(url, () => mockFetch(url)), (body) => ({ etag: ETAG, body })),
  getBuffer: (url, etag) =>
    etag === ETAG
      ? Effect.succeed(undefined)
      : Effect.map(answer(url, () => mockBinary(url)), (a) => ({ etag: ETAG, version: a.version, body: a.body })),
  championSummary: answer("/api/champion-list", () => read("champion-list"))
})
