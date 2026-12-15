// The mock server: answers the routes of the API from the snapshot in `src/mock/`, with the contract's parameters.
// MOCK: the snapshot has one period. The period changes nothing; a champion filter scales the games and moves the
// percentiles by a stable amount, so the screens can be seen reacting. Ratings are computed like `src/ratings.rs`
// does, from the weights of `mock/ratings.json` (the shape of `GET /api/ratings`) and the snapshot's percentiles.
import { Effect, Layer } from "effect"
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
const fold = (s: string) => s.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase()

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
  const all = (await read<PlayersPage>("players")).players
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

const answer = (url: string, read: () => Promise<unknown>) =>
  Effect.tryPromise({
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
  championSummary: answer("/api/champion-list", () => read("champion-list"))
})
