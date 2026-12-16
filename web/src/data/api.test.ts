import { describe, expect, it } from "@effect/vitest"
import { Effect, Fiber, Layer, Stream } from "effect"
import {
  type Answer,
  Api,
  catalog,
  player,
  players,
  type PlayersQuery,
  ratingCatalog,
  swr,
  userWaiting
} from "./api.ts"
import { errorText, HttpError, NetworkError } from "./errors.ts"
import { ApiMock } from "./mock.ts"

const query = (over: Partial<PlayersQuery> = {}): PlayersQuery => ({
  period: "30",
  role: "",
  q: "",
  tracked: false,
  champion: "",
  tier: "",
  lp_min: "",
  lp_max: "",
  sort: "lp",
  dir: "desc",
  limit: 50,
  offset: 0,
  ...over
})

/** An `Api` answering `body` to every request, counting them. */
const fake = (answer: (url: string, etag: string | null) => Effect.Effect<Answer, HttpError | NetworkError>) => {
  const calls: Array<string> = []
  const layer = Layer.succeed(Api, {
    get: (url, etag) => Effect.suspend(() => (calls.push(url), answer(url, etag))),
    getBuffer: (url) => Effect.fail(new HttpError({ url, status: 500 })),
    championSummary: Effect.succeed([])
  })
  return { calls, layer }
}

const detail = (puuid: string, over: Record<string, unknown> = {}) => ({
  puuid,
  riot_id: "Clever Cricket#MOCK",
  main_role: "MIDDLE",
  tier: "CHALLENGER",
  rank: "I",
  league_points: 900,
  games: 0,
  winrate: null,
  roles: [],
  champions: [],
  metrics: [],
  recent_games: [],
  ...over
})

describe("Api against the mock snapshot", () => {
  it.effect("decodes a page of players, filtered and sorted like the server", () =>
    Effect.gen(function*() {
      const page = yield* players(query()).fetch
      expect(page.total).toBe(20)
      expect(page.players).toHaveLength(20)
      const mid = yield* players(query({ role: "MIDDLE" })).fetch
      expect(mid.total).toBeGreaterThan(0)
      expect(mid.players.every((p) => p.main_role === "MIDDLE")).toBe(true)
    }).pipe(Effect.provide(ApiMock)))

  it.effect("keeps the answer: `peek` gives it at once, a second fetch the same object", () =>
    Effect.gen(function*() {
      const r = players(query({ sort: "games" }))
      expect(r.peek()).toBeUndefined()
      const first = yield* r.fetch
      expect(r.peek()).toBe(first)
      expect(yield* r.fetch).toBe(first)
    }).pipe(Effect.provide(ApiMock)))

  it.effect("loads the catalog with its categories, in display order", () =>
    Effect.gen(function*() {
      const c = yield* catalog.fetch
      expect(c.metrics.length).toBeGreaterThan(10)
      expect(c.categories[0]).toMatchObject({ id: "lane", label: "Lane" })
      expect(yield* catalog.fetch).toBe(c)
    }).pipe(Effect.provide(ApiMock)))

  it.effect("answers an unknown route with a 404", () =>
    Effect.gen(function*() {
      const e = yield* Effect.flip(player("nobody", { period: "30", role: "", champion: "" }).fetch)
      expect(e._tag).toBe("HttpError")
      expect(e._tag === "HttpError" && e.status).toBe(404)
    }).pipe(Effect.provide(ApiMock)))
})

describe("Api transport", () => {
  it.effect("revalidates with the ETag and keeps the same object on a 304", () => {
    const api = fake((_, etag) =>
      Effect.succeed(etag === "v1" ? undefined : { etag: "v1", body: detail("etag", { games: 3, winrate: 0.5 }) })
    )
    return Effect.gen(function*() {
      const r = player("etag", { period: "30", role: "", champion: "" })
      const first = yield* r.fetch
      expect(yield* r.fetch).toBe(first)
      expect(api.calls).toHaveLength(2)
    }).pipe(Effect.provide(api.layer))
  })

  it.effect("turns the null win rate of a sheet without games into 0", () => {
    const api = fake(() => Effect.succeed({ etag: null, body: detail("nowr") }))
    return Effect.gen(function*() {
      const d = yield* player("nowr", { period: "7", role: "", champion: "" }).fetch
      expect(d.winrate).toBe(0)
    }).pipe(Effect.provide(api.layer))
  })

  it.effect("fails with a DecodeError on an answer of another shape", () => {
    const api = fake(() => Effect.succeed({ etag: null, body: detail("bad", { games: "many" }) }))
    return Effect.gen(function*() {
      const e = yield* Effect.flip(player("bad", { period: "30", role: "", champion: "" }).fetch)
      expect(e._tag).toBe("DecodeError")
      expect(errorText(e)).toBe("Unexpected answer from the server")
    }).pipe(Effect.provide(api.layer))
  })

  it.effect("treats a 404 rating catalog as empty and lets other failures through", () => {
    const missing = fake((url) => Effect.fail(new HttpError({ url, status: 404 })))
    const failing = fake((url) => Effect.fail(new HttpError({ url, status: 500 })))
    return Effect.gen(function*() {
      expect(yield* ratingCatalog.pipe(Effect.provide(missing.layer))).toEqual([])
      const e = yield* Effect.flip(ratingCatalog.pipe(Effect.provide(failing.layer)))
      expect(e._tag).toBe("HttpError")
      expect(e._tag === "HttpError" && e.status).toBe(500)
    })
  })

  it.effect("passes HTTP and network failures through, as tagged errors", () => {
    const api = fake((url) =>
      url.includes("down")
        ? Effect.fail(new NetworkError({ url, reason: "Failed to fetch" }))
        : Effect.fail(new HttpError({ url, status: 500 }))
    )
    return Effect.gen(function*() {
      const http = yield* Effect.flip(player("x", { period: "30", role: "", champion: "" }).fetch)
      expect(errorText(http)).toBe("Server error (500)")
      const net = yield* Effect.flip(player("down", { period: "30", role: "", champion: "" }).fetch)
      expect(net._tag).toBe("NetworkError")
    }).pipe(Effect.provide(api.layer))
  })

  it.live("shares one request between the screens that ask at once", () => {
    const api = fake(() => Effect.as(Effect.sleep("10 millis"), { etag: null, body: detail("shared") }))
    return Effect.gen(function*() {
      const r = player("shared", { period: "30", role: "", champion: "" })
      const [a, b] = yield* Effect.all([r.fetch, r.fetch], { concurrency: "unbounded" })
      expect(a).toBe(b)
      expect(api.calls).toHaveLength(1)
    }).pipe(Effect.provide(api.layer))
  })

  it.live("cuts the request when nobody waits for it any more", () => {
    let cut = false
    const api = fake(() => Effect.never.pipe(Effect.onInterrupt(() => Effect.sync(() => void (cut = true)))))
    return Effect.gen(function*() {
      const waiting = yield* Effect.forkChild(player("cut", { period: "30", role: "", champion: "" }).fetch)
      yield* Effect.sleep("5 millis")
      yield* Fiber.interrupt(waiting)
      yield* Effect.sleep("5 millis")
      expect(cut).toBe(true)
    }).pipe(Effect.provide(api.layer))
  })

  it.live("leaves no request of the user counted, however the waiting ends", () => {
    const api = fake(() => Effect.never)
    return Effect.gen(function*() {
      // Interrupted at once, before or after joining: the background must not stay blocked.
      for (let i = 0; i < 20; i++) {
        const waiting = yield* Effect.forkChild(player(`count-${i}`, { period: "30", role: "", champion: "" }).fetch)
        if (i % 2 === 1) yield* Effect.yieldNow
        yield* Fiber.interrupt(waiting)
      }
      expect(userWaiting()).toBe(false)
    }).pipe(Effect.provide(api.layer))
  })

  it.effect("stale-while-revalidate: the kept answer first, then the new one when it changed", () => {
    let version = 0
    const api = fake(() => Effect.sync(() => ({ etag: null, body: detail("swr", { games: ++version }) })))
    return Effect.gen(function*() {
      const r = player("swr", { period: "30", role: "", champion: "" })
      const games = (s: Stream.Stream<number, never, Api>) => Stream.runCollect(s)
      const toGames = (d: { readonly games: number }) => d.games
      expect(yield* games(swr(r, toGames, () => -1))).toEqual([1])
      expect(yield* games(swr(r, toGames, () => -1))).toEqual([1, 2])
    }).pipe(Effect.provide(api.layer))
  })

  it.effect("keeps a kept answer on screen when revalidating fails", () => {
    let fail = false
    const api = fake(() =>
      fail
        ? Effect.fail(new HttpError({ url: "x", status: 503 }))
        : Effect.succeed({ etag: null, body: detail("keep", { games: 7 }) })
    )
    return Effect.gen(function*() {
      const r = player("keep", { period: "30", role: "", champion: "" })
      yield* r.fetch
      fail = true
      expect(yield* Stream.runCollect(swr(r, (d) => d.games, (): number => -1))).toEqual([7])
    }).pipe(Effect.provide(api.layer))
  })
})
