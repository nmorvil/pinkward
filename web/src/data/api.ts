// The API as the screens see it: the requests (`players`, `player`, ...), one cache for every screen, and the `Api`
// service that answers them. The answers are decoded with the Schemas of `schema.ts`; a failure is an `ApiError`
// (`errors.ts`). `ApiLive` asks the server (`src/serve.rs`); `ApiMock` (`mock.ts`) answers from the snapshot in
// `src/mock/`. The layer is chosen at start-up (`main.ts`: `?mock=1`).
import { Cause, Context, Deferred, Effect, Exit, Fiber, Layer, Schema, Stream } from "effect"
import { locale } from "../i18n/index.ts"
import { Aborted, type ApiError, DecodeError, HttpError, NetworkError } from "./errors.ts"
import {
  ApiCategory,
  ApiChampion,
  ApiChampionPlayed,
  ApiDuo,
  ApiMetric,
  ApiPlayerDetail,
  ApiRankPoint,
  ApiRatingInfo,
  Catalog,
  ChampionSummary,
  type Localized,
  PlayerContext,
  PlayersPage
} from "./schema.ts"

export * from "./schema.ts"

/** The period, in days, that every route takes. The longest one covers all the collected history. */
export const PERIODS = ["7", "14", "30"] as const
export type Period = (typeof PERIODS)[number]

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

export interface PlayerQuery {
  readonly period: string
  /** "" for the main role. */
  readonly role: string
  /** "" for all champions. */
  readonly champion: string
}

// ---- The service -------------------------------------------------------------------------------

/** What a GET answers: the body and its `ETag`, or nothing when the server says the kept answer still holds (304). */
export type Answer = { readonly etag: string | null; readonly body: unknown } | undefined

/** What a binary GET answers: the bytes, their `ETag` and the data version (`x-pinkward-data`). */
export type BinaryAnswer = {
  readonly etag: string | null
  readonly version: string
  readonly body: ArrayBuffer
} | undefined

export class Api extends Context.Service<Api, {
  /** GET `url` (an `/api/...` path); with `etag`, nothing when it still matches. */
  readonly get: (url: string, etag: string | null) => Effect.Effect<Answer, HttpError | NetworkError>
  /** GET a binary answer (`/api/plane...`): the bytes are not parsed here. */
  readonly getBuffer: (url: string, etag: string | null) => Effect.Effect<BinaryAnswer, HttpError | NetworkError>
  /** The champions' summary (Community Dragon's `champion-summary.json`, or the snapshot's). */
  readonly championSummary: Effect.Effect<unknown, HttpError | NetworkError>
}>()("pinkward/Api") {}

/**
 * A command handler that asks the API, for `Command.Service`'s `toLayer`: it runs with the `Api` the command's layer
 * was built with (`main.ts` provides it to the whole application).
 */
export const viaApi = {
  effect: <A, M, E>(f: (args: A) => Effect.Effect<M, E, Api>) =>
    Effect.map(Effect.context<Api>(), (ctx) => (args: A) => Effect.provideContext(f(args), ctx)),
  stream: <A, M, E>(f: (args: A) => Stream.Stream<M, E, Api>) =>
    Effect.map(Effect.context<Api>(), (ctx) => (args: A) => Stream.provideContext(f(args), ctx))
}

const COMMUNITY_DRAGON = "https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global/default/v1"

/** A request that hangs (a restarting server, a dead connection) fails after this, and the screen offers to retry. */
const REQUEST_TIMEOUT = "20 seconds"
const timedOut = (url: string) =>
  Effect.timeoutOrElse({
    duration: REQUEST_TIMEOUT,
    orElse: () => Effect.fail(new NetworkError({ url, reason: `no answer in ${REQUEST_TIMEOUT}` }))
  })

/** One `fetch`, cut when the fiber asking is interrupted. The browser's HTTP cache is bypassed: ours is below. */
const httpGet = (url: string, etag: string | null): Effect.Effect<Answer, HttpError | NetworkError> =>
  Effect.tryPromise({
    try: (signal) =>
      fetch(url, { signal, cache: "no-store", ...(etag === null ? {} : { headers: { "If-None-Match": etag } }) })
        .then(async (r): Promise<Answer | number> => {
          if (r.status === 304 && etag !== null) return undefined
          if (!r.ok) return r.status
          return { etag: r.headers.get("etag"), body: await r.json() }
        }),
    catch: (e) => new NetworkError({ url, reason: e instanceof Error ? e.message : String(e) })
  }).pipe(
    Effect.flatMap((a) => typeof a === "number" ? Effect.fail(new HttpError({ url, status: a })) : Effect.succeed(a)),
    timedOut(url)
  )

/** One binary GET, cut when the fiber asking is interrupted; the browser's HTTP cache is bypassed like `httpGet`. */
const httpGetBuffer = (url: string, etag: string | null): Effect.Effect<BinaryAnswer, HttpError | NetworkError> =>
  Effect.tryPromise({
    try: (signal) =>
      fetch(url, { signal, cache: "no-store", ...(etag === null ? {} : { headers: { "If-None-Match": etag } }) })
        .then(async (r): Promise<BinaryAnswer | number> => {
          if (r.status === 304 && etag !== null) return undefined
          if (!r.ok) return r.status
          return {
            etag: r.headers.get("etag"),
            version: r.headers.get("x-pinkward-data") ?? "",
            body: await r.arrayBuffer()
          }
        }),
    catch: (e) => new NetworkError({ url, reason: e instanceof Error ? e.message : String(e) })
  }).pipe(
    Effect.flatMap((a) => typeof a === "number" ? Effect.fail(new HttpError({ url, status: a })) : Effect.succeed(a)),
    timedOut(url)
  )

/** The server's API. */
export const ApiLive = Layer.succeed(Api, {
  get: httpGet,
  getBuffer: httpGetBuffer,
  championSummary: Effect.map(httpGet(`${COMMUNITY_DRAGON}/champion-summary.json`, null), (a) => a?.body)
})

// ---- One cache for every screen ----------------------------------------------------------------
// Each answer is kept, decoded, by its address with its `ETag` (a few hundred, least recently used dropped). A screen
// gets the kept answer at once and asks again behind it (`If-None-Match`): the server answers 304 without a query, and
// the screen keeps the same object, so nothing is drawn again (`h.lazy` compares by identity).
// The cache is module state, not part of the service: the screens' pure `update`s read it (`peek`) to show a kept
// answer in the frame of the click, and no service can be reached from there. It only memoizes answers; every request
// goes through `Api`.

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

type Decode = (raw: unknown) => Effect.Effect<unknown, DecodeError>

const ask = (path: string, decode: Decode): Effect.Effect<Entry, ApiError, Api> =>
  Effect.gen(function*() {
    const prev = entries.get(path)
    const answer = yield* (yield* Api).get(path, prev?.etag ?? null)
    // A 304 only answers a request that sent the ETag of a kept answer.
    if (answer === undefined) return remember(path, prev!)
    return remember(path, { etag: answer.etag, value: yield* decode(answer.body) })
  }).pipe(
    // The screens show a plain sentence (`errorText`); the detail is for whoever opens the console.
    Effect.tapError((e) => Effect.logWarning(`${path}: ${e._tag}`, e))
  )

/** A request on the wire, shared by everyone who asks the same address; cut when nobody waits any more. */
interface Flight {
  readonly fiber: Fiber.Fiber<Entry, ApiError>
  users: number
}
const inflight = new Map<string, Flight>()

// What the user asked comes first: background work (`prefetchPlayer`) never runs while a request of the user is on
// its way, and a new one cuts it.
let userRequests = 0
const background = new Set<() => void>()

/** A request of the user is on its way: background work waits. */
export const userWaiting = () => userRequests > 0

// The sharing stays by hand: Effect's request batching and `Effect.cached` share an answer, but neither cuts the request
// when the last one waiting gives up, which is what makes a quick succession of clicks cheap.
const join = (path: string, decode: Decode, user: boolean): Effect.Effect<Entry, ApiError, Api> =>
  Effect.flatMap(Effect.context<Api>(), (context) =>
    Effect.acquireUseRelease(
      // Joining is not interruptible, and leaving always runs: the counts cannot leak.
      Effect.sync(() => {
        let flight = inflight.get(path)
        // A request over is no longer shared, even if its fiber ended before anyone could drop it.
        if (flight === undefined || flight.fiber.pollUnsafe() !== undefined) {
          const started: Flight = { fiber: Effect.runForkWith(context)(ask(path, decode)), users: 0 }
          started.fiber.addObserver(() => {
            if (inflight.get(path) === started) inflight.delete(path)
          })
          flight = started
          if (started.fiber.pollUnsafe() === undefined) inflight.set(path, started)
          else inflight.delete(path)
        }
        // Joined before the background is cut: a request both wanted goes on.
        flight.users++
        if (user) {
          userRequests++
          for (const cut of background) cut()
        }
        return flight
      }),
      (f) => Fiber.await(f.fiber),
      (f) =>
        Effect.sync(() => {
          if (user) userRequests--
          f.users--
          if (f.users === 0 && f.fiber.pollUnsafe() === undefined) {
            if (inflight.get(path) === f) inflight.delete(path)
            f.fiber.interruptUnsafe()
          }
        })
    ).pipe(
      Effect.flatMap((exit) =>
        Exit.isSuccess(exit)
          ? Effect.succeed(exit.value)
          : Cause.hasInterruptsOnly(exit.cause)
          ? Effect.fail(new Aborted({ url: path }))
          : Effect.failCause(exit.cause)
      )
    ))

/**
 * One request of the API. `peek` is the last answer seen, at once (undefined: never asked); `fetch` asks the server,
 * and gives back the very same object when the answer has not changed. Interrupting `fetch` cuts the request when no
 * one else waits for it.
 */
export interface Resource<A> {
  readonly key: string
  readonly peek: () => A | undefined
  readonly fetch: Effect.Effect<A, ApiError, Api>
  /** `fetch` as background work: it does not count as a request of the user, and does not cut the background. */
  readonly warm: Effect.Effect<unknown, ApiError, Api>
}

type Decodable = Schema.Top & { readonly DecodingServices: never }

const resource = <S extends Decodable>(path: string, schema: S): Resource<S["Type"]> => {
  const parse = Schema.decodeUnknownEffect(schema)
  const decode: Decode = (raw) => Effect.mapError(parse(raw), (e) => new DecodeError({ url: path, issue: e.message }))
  return {
    key: path,
    peek: () => entries.get(path)?.value as S["Type"] | undefined,
    fetch: Effect.map(join(path, decode, true), (e) => e.value as S["Type"]),
    warm: join(path, decode, false)
  }
}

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
    peek: () => {
      const parts = rs.map((r) => r.peek())
      return parts.some((p) => p === undefined) ? undefined : compose(parts)
    },
    fetch: Effect.map(Effect.all(rs.map((r) => r.fetch), { concurrency: "unbounded" }), compose),
    warm: Effect.all(rs.map((r) => r.warm), { concurrency: "unbounded" })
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
  resource(
    `/api/players${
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
    }`,
    PlayersPage
  )

const ratings = all([resource("/api/ratings", Schema.Array(ApiRatingInfo))] as const, (r) => r.map(localized))

/** The rating catalog in the interface language. Old servers have no ratings: a 404 is an empty catalog, not an error. */
export const ratingCatalog: Effect.Effect<ReadonlyArray<ApiRatingInfo>, ApiError, Api> = ratings.fetch.pipe(
  Effect.catchIf(
    (e) => e._tag === "HttpError" && e.status === 404,
    () => Effect.succeed([])
  )
)

/** The champions' display names from Community Dragon, by Riot name and by id. */
export interface ChampionNames {
  readonly byAlias: ReadonlyMap<string, string>
  readonly byId: ReadonlyMap<number, string>
}
export const EMPTY_CHAMPION_NAMES: ChampionNames = { byAlias: new Map(), byId: new Map() }

const summaryUrl = `${COMMUNITY_DRAGON}/champion-summary.json`
const decodeSummary = (raw: unknown) =>
  Schema.decodeUnknownEffect(Schema.Array(ChampionSummary))(raw).pipe(
    Effect.mapError((e) => new DecodeError({ url: summaryUrl, issue: e.message }))
  )
const emptyNamesAfter = (e: HttpError | NetworkError | DecodeError) =>
  Effect.logWarning(`champion names unavailable: ${e._tag}`, e).pipe(Effect.as(EMPTY_CHAMPION_NAMES))
const loadChampionNames: Effect.Effect<ChampionNames, never, Api> = Api.use((api) => api.championSummary).pipe(
  Effect.flatMap(decodeSummary),
  Effect.map((all): ChampionNames => {
    const list = all.filter((c) => c.id > 0)
    return {
      byAlias: new Map(list.map((c) => [c.alias, c.name])),
      byId: new Map(list.map((c) => [c.id, c.name]))
    }
  }),
  Effect.catchTags({
    HttpError: emptyNamesAfter,
    NetworkError: emptyNamesAfter,
    DecodeError: emptyNamesAfter
  })
)
/**
 * The champions' display names ("Wukong" for "MonkeyKing"), asked once a session; empty when Community Dragon does
 * not answer (the screens fall back to Riot's names).
 */
export const championNames: Effect.Effect<ChampionNames, never, Api> = Effect.runSync(Effect.cached(loadChampionNames))

/** The name a champion is shown under; Riot's name when Community Dragon has none (or has not answered). */
export const championDisplayName = (
  riotName: string,
  names: ChampionNames | null | undefined,
  id?: number
): string => (id === undefined ? undefined : names?.byId.get(id)) ?? names?.byAlias.get(riotName) ?? riotName

/** A champion of the picker: `alias` is what the API's `champion` parameter takes. */
export interface ApiChampionRef {
  readonly id: number
  readonly name: string
  readonly alias: string
  /** The games on it in the period and role the picker was asked for. */
  readonly games?: number
}

/** The champions of the picker: those played in the period (and role), most played first. */
export const championsPlayed = (period: string, role: string) =>
  resource(`/api/champions${query({ period, role })}`, Schema.Array(ApiChampionPlayed))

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

export const catalog: Resource<Catalog> = all(
  [resource("/api/metrics", Schema.Array(ApiMetric)), resource("/api/categories", Schema.Array(ApiCategory))] as const,
  (metrics, categories): Catalog => ({ metrics: metrics.map(localized), categories: categories.map(localized) })
)

export const player = (puuid: string, q: PlayerQuery) =>
  resource(
    `/api/players/${enc(puuid)}${query({ period: q.period, role: q.role, champion: q.champion })}`,
    ApiPlayerDetail
  )
export const champions = (puuid: string, period: string) =>
  resource(`/api/players/${enc(puuid)}/champions${query({ period })}`, Schema.Array(ApiChampion))
export const duos = (puuid: string, period: string) =>
  resource(`/api/players/${enc(puuid)}/duos${query({ period })}`, Schema.Array(ApiDuo))
export const rankHistory = (puuid: string, period: string) =>
  resource(`/api/players/${enc(puuid)}/rank-history${query({ period })}`, Schema.Array(ApiRankPoint))

export const playerContext = (puuid: string, period: string): Resource<PlayerContext> =>
  all(
    [champions(puuid, period), duos(puuid, period), rankHistory(puuid, period)] as const,
    (ch, du, rh) => ({ champions: ch, duos: du, rankHistory: rh })
  )

/**
 * Warms the cache with what opening a player's sheet from the list asks (its sheet in the main role, then its
 * context), one request at a time, nothing already seen. Background work: it gives up while the user waits for a
 * request, and when a new one starts; interrupting it cuts its request. True when all of it is in the cache.
 */
export const prefetchPlayer = (puuid: string, period: string): Effect.Effect<boolean, never, Api> =>
  Effect.gen(function*() {
    const cut = yield* Deferred.make<boolean>()
    const stop = () => Deferred.doneUnsafe(cut, Effect.succeed(false))
    const steps = Effect.gen(function*() {
      for (
        const r of [
          player(puuid, { period, role: "", champion: "" }),
          champions(puuid, period),
          duos(puuid, period),
          rankHistory(puuid, period)
        ]
      ) {
        if (userRequests > 0) return false
        if (r.peek() === undefined) yield* r.warm
      }
      return true
    })
    background.add(stop)
    return yield* Effect.raceFirst(steps, Deferred.await(cut)).pipe(
      Effect.ensuring(Effect.sync(() => background.delete(stop))),
      // Cut (Aborted) or failed: the click will ask. Interrupting the fiber itself is not a typed error, and also
      // means the click will ask.
      Effect.catch(() => Effect.succeed(false))
    )
  })

// ---- Stale-while-revalidate, as the commands of the screens use it -------------------------------

/**
 * The kept answer at once (as a message), then the server's when it differs. A failure is a message only when
 * nothing was shown: a kept answer stays on screen. Interrupting the stream cuts the request.
 */
export const swr = <A, M, F = M>(
  r: Resource<A>,
  ok: (value: A) => M,
  failed: (error: ApiError) => F
): Stream.Stream<M | F, never, Api> =>
  Stream.suspend(() => {
    const cached = r.peek()
    const fresh = r.fetch.pipe(
      Effect.map((v): ReadonlyArray<M | F> => (v === cached ? [] : [ok(v)])),
      Effect.catch((e) =>
        cached === undefined
          ? Effect.succeed<ReadonlyArray<M | F>>([failed(e)])
          : Effect.logWarning(`${r.key}: ${e._tag} (keeping the answer shown)`, e).pipe(
            Effect.as<ReadonlyArray<M | F>>([])
          )
      )
    )
    return Stream.concat(
      cached === undefined ? Stream.empty : Stream.succeed(ok(cached)),
      Stream.unwrap(Effect.map(fresh, (ms) => Stream.fromIterable(ms)))
    )
  })
