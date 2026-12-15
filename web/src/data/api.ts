// The API as the screens see it. The types follow the API described in `docs/ARCHITECTURE.md`.
// Responses come from the real API (`src/serve.rs`). `?mock=1` in the address answers from the snapshot in
// `src/mock/` through `./mock.ts` instead (kit, offline development). Every answer goes through one cache
// (stale-while-revalidate, see "Transport"): the screens never fetch on their own.
import { Effect, Stream } from "effect"
import { locale } from "../i18n/index.ts"
import { type ApiCategory, setCategories } from "./categories.ts"

/** The period, in days, that every route takes. The longest one covers all the collected history. */
export const PERIODS = ["7", "14", "30"] as const
export type Period = (typeof PERIODS)[number]

export interface ApiPlayer {
  readonly puuid: string
  /** "Name#TAG". */
  readonly riot_id: string
  /** TOP, JUNGLE, MIDDLE, BOTTOM or UTILITY. */
  readonly main_role: string | null
  readonly tier: string | null
  /** I to IV. */
  readonly rank: string | null
  readonly league_points: number | null
  readonly games: number
  /** 0 to 1. */
  readonly winrate: number
  /** A player of `[collect] players`. */
  readonly tracked: boolean
  /** The percentile (0 to 100) of each metric with enough games, in the main role over the period. */
  readonly percentiles: Readonly<Record<string, number>>
  /** The score (0 to 100) of each rating in the main role, all champions. Absent on servers without ratings. */
  readonly ratings?: Readonly<Record<string, number>>
  /** With the `champion` filter: the rating on that champion, the games on it and the role it was played most in. */
  readonly champion_rating?: number
  readonly champion_games?: number
  readonly champion_role?: string
}

export interface PlayersPage {
  readonly total: number
  readonly players: ReadonlyArray<ApiPlayer>
}

export interface PlayersQuery {
  readonly period: string
  /** TOP, JUNGLE, MIDDLE, BOTTOM, UTILITY or "". */
  readonly role: string
  readonly q: string
  readonly tracked: boolean
  /** A champion name as Riot writes it ("Kaisa", "MonkeyKing"), or "" for no filter. */
  readonly champion: string
  /** Tiers or divisions of a tier, comma separated ("MASTER,DIAMOND_I"), or "" for every rank. */
  readonly tier: string
  /** League points bounds, "" for none. */
  readonly lp_min: string
  readonly lp_max: string
  /** A metric, "lp", "games", "winrate" or "rating:<name>". */
  readonly sort: string
  readonly dir: "asc" | "desc"
  readonly limit: number
  readonly offset: number
  /** Only these players (comma-separated puuids, the watchlist): "" is none. Absent: no such filter. */
  readonly ids?: string
}

/** The texts a catalog entry has in another language. */
export interface Localized {
  readonly label?: string
  readonly short?: string
  readonly description?: string
}

export interface ApiMetric {
  readonly metric: string
  readonly label: string
  /** The abbreviation for tight places ("GD@15"); `label` when absent. */
  readonly short?: string
  readonly description: string
  /** The texts in the other languages (`-- label.fr:` headers), by language tag; `label` and co. are the default. */
  readonly i18n?: Readonly<Record<string, Localized>>
  readonly unit: string
  readonly category: string
  readonly grain: "match" | "player"
  /** `none`: no good side (its percentile is a position, not a grade). */
  readonly direction: "higher" | "lower" | "none"
  /** One of the flagship metrics: the "Overview" columns and the overview pizza. */
  readonly featured: boolean
}

/** A metric of a player, in one role. The label, unit and category are in the catalog. */
export interface ApiMetricStat {
  readonly metric: string
  readonly role: string
  readonly games: number
  readonly avg_value: number
  /** Null for profile metrics (one value per player, no per-game spread). */
  readonly stddev: number | null
  /** 0 to 100, the direction of the metric is already applied (`none`: the plain position). */
  readonly percentile: number | null
  readonly reference_players: number
  /** The window the figures come from: the longest period for profile metrics, whatever was asked. */
  readonly period_days?: number
}

/** A rating of a player (`GET /api/players/{puuid}`): `champion` null is all champions together. */
export interface ApiRating {
  readonly rating: string
  readonly champion: string | null
  readonly games: number
  /** 0 to 100. */
  readonly score: number
  /** The share of the rating's weight that had data. */
  readonly coverage: number
}

/** `GET /api/ratings`. */
export interface ApiRatingInfo {
  readonly rating: string
  readonly label: string
  readonly description: string
  readonly i18n?: Readonly<Record<string, Localized>>
  /** The weights of the rating's metrics: `common`, and a complete table for each role that has its own. */
  readonly weights: {
    readonly common: Readonly<Record<string, number>>
    readonly roles: Readonly<Record<string, Readonly<Record<string, number>>>>
  }
}

/** A champion of the picker: `alias` is what the API's `champion` parameter takes. */
export interface ApiChampionRef {
  readonly id: number
  readonly name: string
  readonly alias: string
  /** The games on it in the period and role the picker was asked for. */
  readonly games?: number
}

/** `GET /api/champions`: a champion played in the period (and role). */
export interface ApiChampionPlayed {
  readonly champion_id: number
  /** Riot's name ("MonkeyKing"): what the `champion` filter takes. */
  readonly champion_name: string
  readonly games: number
}

/** One champion of `champion_metrics`: the percentile of the flagship match metrics on that champion. */
export interface ApiChampionMetrics {
  readonly champion: string
  readonly games: number
  readonly metrics: Readonly<Record<string, number>>
}

export interface ApiGame {
  readonly match_id: string
  /** "2026-12-13 17:32:49.146", UTC. */
  readonly game_start: string
  readonly champion_name: string
  readonly champion_id: number
  readonly role: string
  readonly kills: number
  readonly deaths: number
  readonly assists: number
  readonly win: boolean
  /** LP won or lost, when the rank history tells it for sure; absent otherwise. */
  readonly lp_delta?: number | null
}

export interface ApiPlayerDetail {
  readonly puuid: string
  readonly riot_id: string
  readonly main_role: string | null
  readonly tier: string | null
  readonly rank: string | null
  readonly league_points: number | null
  readonly games: number
  /** 0 to 1. The API sends null with no game in the period; `player()` turns it into 0. */
  readonly winrate: number
  /** The period, the role and the champion the sheet answers for. */
  readonly period_days?: number
  readonly role?: string | null
  readonly champion?: string | null
  /** The roles the player has games in. */
  readonly roles: ReadonlyArray<{ readonly role: string; readonly games: number }>
  /** The champions of the filter. */
  readonly champions: ReadonlyArray<{
    readonly champion_name: string
    readonly champion_id: number
    readonly games: number
  }>
  readonly metrics: ReadonlyArray<ApiMetricStat>
  /** Absent until the API computes ratings. */
  readonly ratings?: ReadonlyArray<ApiRating>
  /** Every champion of the role with enough games, most played first (empty with a champion filter). */
  readonly champion_metrics?: ReadonlyArray<ApiChampionMetrics>
  readonly recent_games: ReadonlyArray<ApiGame>
}

export interface PlayerQuery {
  readonly period: string
  /** "" for the main role. */
  readonly role: string
  /** "" for all champions. */
  readonly champion: string
}

export interface ApiChampion {
  readonly champion_id: number
  readonly champion_name: string
  readonly games: number
  readonly winrate: number
  readonly kills: number
  readonly deaths: number
  readonly assists: number
  readonly kda: number
}

export interface ApiDuo {
  readonly puuid: string
  readonly riot_id: string
  readonly games: number
  readonly winrate: number
}

export interface ApiRankPoint {
  /** When the state started (first reading showing it): "2026-12-13 18:47:01.008", UTC. */
  readonly collected_at: string
  /** The last reading that showed it, UTC. */
  readonly seen_until: string
  readonly queue_type: string
  readonly tier: string
  readonly rank: string
  readonly league_points: number
  /** One continuous scale: 400 per tier and 100 per division up to Diamond, then LP above Master 0 (2800). */
  readonly ladder: number
  readonly wins: number
  readonly losses: number
}

// ---- Transport: one cache for every screen ------------------------------------------------------
// Each answer is kept by its address with its `ETag` (a few hundred, least recently used dropped). A screen gets the
// kept answer at once and asks again behind it (`If-None-Match`): the server answers 304 without a query, and the
// screen keeps the same object, so nothing is drawn again. The browser's HTTP cache is bypassed: this one is it.

interface Entry {
  readonly etag: string | null
  readonly value: unknown
}

const MAX_ENTRIES = 400
const entries = new Map<string, Entry>()

const remember = (path: string, e: Entry) => {
  entries.delete(path)
  entries.set(path, e)
  if (entries.size > MAX_ENTRIES) entries.delete(entries.keys().next().value!)
  return e
}

const realFetch = async (
  path: string,
  prev: Entry | undefined,
  decode: (raw: unknown) => unknown,
  signal: AbortSignal
) => {
  const r = await fetch(path, {
    signal,
    cache: "no-store",
    ...(prev?.etag ? { headers: { "If-None-Match": prev.etag } } : {})
  })
  if (r.status === 304 && prev !== undefined) return remember(path, prev)
  if (!r.ok) throw new Error(`${r.status} ${path}`)
  return remember(path, { etag: r.headers.get("etag"), value: decode(await r.json()) })
}

// The snapshot never changes: a kept answer is the answer.
const mockFetch = async (path: string, prev: Entry | undefined, decode: (raw: unknown) => unknown) =>
  prev ?? remember(path, { etag: null, value: decode(await (await import("./mock.ts")).mockFetch(path)) })

const useMock = new URLSearchParams(location.search).get("mock") === "1"

/** The requests on the wire, shared by everyone who asks the same address; cut when nobody waits any more. */
const inflight = new Map<string, { readonly promise: Promise<Entry>; readonly ctl: AbortController; users: number }>()

const aborted = () => new DOMException("Aborted", "AbortError")

const shared = (path: string, decode: (raw: unknown) => unknown, signal: AbortSignal | undefined): Promise<Entry> => {
  if (signal?.aborted === true) return Promise.reject(aborted())
  let f = inflight.get(path)
  if (f === undefined) {
    const ctl = new AbortController()
    const prev = entries.get(path)
    const promise = useMock ? mockFetch(path, prev, decode) : realFetch(path, prev, decode, ctl.signal)
    const flight = { promise, ctl, users: 0 }
    const drop = () => {
      if (inflight.get(path) === flight) inflight.delete(path)
    }
    promise.then(drop, drop)
    inflight.set(path, f = flight)
  }
  const flight = f
  // Without a signal the caller cannot give up: the request is never cut under it.
  flight.users++
  if (signal === undefined) return flight.promise
  return new Promise<Entry>((resolve, reject) => {
    let done = false
    const leave = () => {
      if (done) return false
      done = true
      signal.removeEventListener("abort", onAbort)
      flight.users--
      return true
    }
    const onAbort = () => {
      if (!leave()) return
      if (flight.users === 0) {
        if (inflight.get(path) === flight) inflight.delete(path)
        flight.ctl.abort()
      }
      reject(aborted())
    }
    signal.addEventListener("abort", onAbort)
    flight.promise.then((e) => leave() && resolve(e), (e: unknown) => leave() && reject(e))
  })
}

/**
 * One request of the API. `cached` is the last answer seen, at once (undefined: never asked); `fetch` asks the
 * server, and gives back the very same object when the answer has not changed. Aborting `signal` cuts the request
 * when no one else waits for it.
 */
export interface Resource<T> {
  readonly key: string
  readonly cached: () => T | undefined
  readonly fetch: (signal?: AbortSignal) => Promise<T>
  /** `fetch` as background work: it does not count as a request of the user, and does not cut the background. */
  readonly warm: (signal: AbortSignal) => Promise<unknown>
}

// What the user asked comes first: background work (`prefetchPlayer`) never runs while a request of the user is on
// its way, and a new one cuts it.
let userRequests = 0
const background = new Set<AbortController>()

/** A request of the user is on its way: background work waits. */
export const userWaiting = () => userRequests > 0

const resource = <T>(path: string, decode: (raw: unknown) => unknown = (x) => x): Resource<T> => ({
  key: path,
  cached: () => entries.get(path)?.value as T | undefined,
  fetch: async (signal) => {
    // Joined before the background is cut: a request both wanted goes on.
    const answer = shared(path, decode, signal)
    userRequests++
    for (const c of background) c.abort()
    try {
      return (await answer).value as T
    } finally {
      userRequests--
    }
  },
  warm: (signal) => shared(path, decode, signal)
})

const composites = new Map<string, { readonly parts: ReadonlyArray<unknown>; readonly value: unknown }>()

/** Several requests as one: the same object while none of the parts changes. */
const all = <A extends ReadonlyArray<unknown>, T>(
  rs: { readonly [K in keyof A]: Resource<A[K]> },
  build: (...parts: A) => T
): Resource<T> => {
  const key = rs.map((r) => r.key).join(" ")
  const compose = (parts: ReadonlyArray<unknown>): T => {
    const last = composites.get(key)
    if (last !== undefined && last.parts.every((p, i) => p === parts[i])) return last.value as T
    const value = build(...(parts as unknown as A))
    composites.delete(key)
    composites.set(key, { parts, value })
    if (composites.size > MAX_ENTRIES) composites.delete(composites.keys().next().value!)
    return value
  }
  return {
    key,
    cached: () => {
      const parts = rs.map((r) => r.cached())
      return parts.some((p) => p === undefined) ? undefined : compose(parts)
    },
    fetch: async (signal) => compose(await Promise.all(rs.map((r) => r.fetch(signal)))),
    warm: (signal) => Promise.all(rs.map((r) => r.warm(signal)))
  }
}

const enc = encodeURIComponent
const query = (o: Record<string, string | number>) =>
  `?${Object.entries(o).map(([k, v]) => `${k}=${enc(String(v))}`).join("&")}`

/** The entry with the texts of the interface language, when the catalog has them (else the default ones stay). */
const localized = <T extends { readonly i18n?: Readonly<Record<string, Localized>> }>(entry: T): T => {
  const tag = locale().toLowerCase()
  const texts = entry.i18n?.[tag] ?? entry.i18n?.[tag.split("-")[0]!]
  return texts === undefined ? entry : { ...entry, ...texts }
}

// ---- What the screens ask ------------------------------------------------------------------------

/** One page of the scouting list: the server filters, sorts and paginates. */
export const players = (q: PlayersQuery) =>
  resource<PlayersPage>(`/api/players${
    query({
      period: q.period,
      role: q.role,
      q: q.q,
      tracked: q.tracked ? "1" : "",
      champion: q.champion,
      tier: q.tier,
      lp_min: q.lp_min,
      lp_max: q.lp_max,
      sort: q.sort,
      dir: q.dir,
      limit: q.limit,
      offset: q.offset,
      ...(q.ids === undefined ? {} : { ids: q.ids })
    })
  }`)
/** Old servers have no ratings: that is an empty catalog, not an error. */
export const ratingCatalog = (): Promise<ReadonlyArray<ApiRatingInfo>> =>
  resource<ReadonlyArray<ApiRatingInfo>>("/api/ratings").fetch().then((all) => all.map(localized)).catch(() => [])
const COMMUNITY_DRAGON = "https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global/default/v1"
/** The champions' display names from Community Dragon, by Riot name and by id. */
export interface ChampionNames {
  readonly byAlias: ReadonlyMap<string, string>
  readonly byId: ReadonlyMap<number, string>
}
export const EMPTY_CHAMPION_NAMES: ChampionNames = { byAlias: new Map(), byId: new Map() }
let names: Promise<ChampionNames> | undefined
/** The champions' display names ("Wukong" for "MonkeyKing"), from Community Dragon; asked once a session. */
export const championNames = (): Promise<ChampionNames> =>
  names ??= (async () => {
    const all = useMock
      ? await resource("/api/champion-list").fetch()
      : await (await fetch(`${COMMUNITY_DRAGON}/champion-summary.json`)).json()
    const list = (all as ReadonlyArray<ApiChampionRef>).filter((c) => c.id > 0)
    return {
      byAlias: new Map(list.map((c) => [c.alias, c.name])),
      byId: new Map(list.map((c) => [c.id, c.name]))
    }
  })().catch(() => EMPTY_CHAMPION_NAMES)
/** The name a champion is shown under; Riot's name when Community Dragon has none (or has not answered). */
export const championDisplayName = (
  riotName: string,
  names: ChampionNames | null | undefined,
  id?: number
): string => (id === undefined ? undefined : names?.byId.get(id)) ?? names?.byAlias.get(riotName) ?? riotName
/** The champions of the picker: those played in the period (and role), most played first. */
export const championsPlayed = (period: string, role: string) =>
  resource<ReadonlyArray<ApiChampionPlayed>>(`/api/champions${query({ period, role })}`)
/** The picker's entries, named for display (Riot's name when Community Dragon does not answer). */
export const championRefs = (
  played: ReadonlyArray<ApiChampionPlayed>,
  names: ChampionNames
): ReadonlyArray<ApiChampionRef> =>
  played.map((c) => ({
    id: c.champion_id,
    name: championDisplayName(c.champion_name, names, c.champion_id),
    alias: c.champion_name,
    games: c.games
  }))
/** The metric catalog; loads the categories with it (`categories.ts`). */
export const metrics = () =>
  Promise.all([
    resource<ReadonlyArray<ApiMetric>>("/api/metrics").fetch(),
    resource<ReadonlyArray<ApiCategory>>("/api/categories").fetch()
  ]).then(([all, categories]) => {
    setCategories(categories.map(localized))
    return all.map(localized)
  })
export const player = (puuid: string, q: PlayerQuery) =>
  resource<ApiPlayerDetail>(
    `/api/players/${enc(puuid)}${query({ period: q.period, role: q.role, champion: q.champion })}`,
    (raw) => ({ ...(raw as ApiPlayerDetail), winrate: (raw as ApiPlayerDetail).winrate ?? 0 })
  )
export const champions = (puuid: string, period: string) =>
  resource<ReadonlyArray<ApiChampion>>(`/api/players/${enc(puuid)}/champions${query({ period })}`)
export const duos = (puuid: string, period: string) =>
  resource<ReadonlyArray<ApiDuo>>(`/api/players/${enc(puuid)}/duos${query({ period })}`)
export const rankHistory = (puuid: string, period: string) =>
  resource<ReadonlyArray<ApiRankPoint>>(`/api/players/${enc(puuid)}/rank-history${query({ period })}`)

/** What goes with a player whatever the role and the champion: the pool, the duos, the LP curve. */
export interface PlayerContext {
  readonly champions: ReadonlyArray<ApiChampion>
  readonly duos: ReadonlyArray<ApiDuo>
  readonly rankHistory: ReadonlyArray<ApiRankPoint>
}

export const playerContext = (puuid: string, period: string): Resource<PlayerContext> =>
  all(
    [champions(puuid, period), duos(puuid, period), rankHistory(puuid, period)] as const,
    (ch, du, rh) => ({ champions: ch, duos: du, rankHistory: rh })
  )

/**
 * Warms the cache with what opening a player's sheet from the list asks (its sheet in the main role, then its
 * context), one request at a time, nothing already seen. Background work: it gives up while the user waits for a
 * request, and when a new one starts. Aborting `signal` stops it too. True when all of it is in the cache.
 */
export const prefetchPlayer = async (puuid: string, period: string, signal: AbortSignal): Promise<boolean> => {
  const ctl = new AbortController()
  const stop = () => ctl.abort()
  signal.addEventListener("abort", stop)
  background.add(ctl)
  try {
    for (
      const r of [
        player(puuid, { period, role: "", champion: "" }),
        champions(puuid, period),
        duos(puuid, period),
        rankHistory(puuid, period)
      ]
    ) {
      if (userRequests > 0 || ctl.signal.aborted) return false
      if (r.cached() === undefined) await r.warm(ctl.signal)
    }
    return !ctl.signal.aborted
  } catch {
    // Cut or failed: the click will ask.
    return false
  } finally {
    background.delete(ctl)
    signal.removeEventListener("abort", stop)
  }
}

// ---- Stale-while-revalidate, as the commands of the screens use it -------------------------------

/**
 * The kept answer at once (as a message), then the server's when it differs. A failure is a message only when
 * nothing was shown: a kept answer stays on screen. Interrupting the stream aborts the request.
 */
export const swr = <T, M>(r: Resource<T>, ok: (value: T) => M, failed: (reason: string) => M): Stream.Stream<M> =>
  Stream.suspend(() => {
    const cached = r.cached()
    const fresh = Effect.tryPromise({ try: (signal) => r.fetch(signal), catch: (e) => String(e) }).pipe(
      Effect.map((v): ReadonlyArray<M> => (v === cached ? [] : [ok(v)])),
      Effect.catch((reason) => Effect.succeed(cached === undefined ? [failed(reason)] : []))
    )
    return Stream.concat(
      cached === undefined ? Stream.empty : Stream.succeed(ok(cached)),
      Stream.unwrap(Effect.map(fresh, (ms) => Stream.fromIterable(ms)))
    )
  })
