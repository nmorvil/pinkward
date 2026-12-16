import { describe, expect, it } from "@effect/vitest"
import { Effect } from "effect"
import { afterEach, vi } from "vitest"
import type { ApiPlayer } from "./api.ts"
import {
  changesOf,
  exportText,
  idsOf,
  importText,
  isWatched,
  ladderLp,
  markSeen,
  observe,
  type Seen,
  seenSince,
  startVisit,
  toggle,
  type Watched,
  WatchStore,
  WatchStoreLive
} from "./watch.ts"

const seen = (over: Partial<Seen> = {}): Seen => ({
  at: 1_000,
  games: 50,
  tier: "DIAMOND",
  rank: "II",
  lp: 40,
  role: "MIDDLE",
  ratingName: "overall",
  rating: 60,
  percentiles: { gold_diff_15: 70, cs_at_10: 55 },
  ...over
})

const watched = (over: Partial<Watched> = {}): Watched => ({
  puuid: "p1",
  riot_id: "Tea#2299",
  added: 500,
  ...over
})

const player = (over: Partial<ApiPlayer> = {}): ApiPlayer => ({
  puuid: "p1",
  riot_id: "Tea#2299",
  main_role: "MIDDLE",
  tier: "DIAMOND",
  rank: "II",
  league_points: 40,
  games: 50,
  winrate: 0.5,
  tracked: false,
  percentiles: { gold_diff_15: 70, cs_at_10: 55 },
  ratings: { overall: 60 },
  ...over
})

const file = (players: unknown, version: unknown = 1) => JSON.stringify({ pinkward: "watchlist", version, players })

describe("watchlist file", () => {
  it("writes the versioned file and reads it back", () => {
    const list = [watched({ seen: seen(), last: seen({ at: 2_000 }) })]
    const text = exportText(list)
    expect(JSON.parse(text)).toEqual({
      pinkward: "watchlist",
      version: 1,
      players: [{ puuid: "p1", riot_id: "Tea#2299", added: 500 }]
    })
    expect(importText([], text)).toEqual({
      list: [{ puuid: "p1", riot_id: "Tea#2299", added: 500 }],
      added: 1,
      dropped: 0
    })
  })

  it("imports new players once, skipping duplicates and invalid entries", () => {
    const list = [watched({ puuid: "p1" })]
    const text = file([
      { puuid: "p1", riot_id: "Old#1", added: 1 },
      { puuid: "p2", riot_id: "Two#2", added: 2 },
      { puuid: "p2", riot_id: "Other#2", added: 3 },
      { puuid: "", riot_id: "Empty#1", added: 4 },
      { riot_id: "NoPuuid#1", added: 5 }
    ])
    expect(importText(list, text)).toEqual({
      list: [watched({ puuid: "p1" }), { puuid: "p2", riot_id: "Two#2", added: 2 }],
      added: 1,
      dropped: 2
    })
  })

  it("keeps a player whose snapshots are unreadable or come from an older file", () => {
    const text = JSON.stringify({
      pinkward: "watchlist",
      version: 1,
      players: [
        { puuid: "a", seen: { at: "yesterday" } },
        { puuid: "b", riot_id: "B#1", added: 5, last: { at: 1, games: 3, percentiles: { kda: 80 } } }
      ]
    })
    const read = importText([], text)
    expect(read?.dropped).toBe(0)
    expect(read?.list.map((w) => w.puuid)).toEqual(["a", "b"])
  })

  it("refuses an unsupported version or a file that is not a watchlist", () => {
    expect(importText([], file([], 2))).toBeUndefined()
    expect(importText([], JSON.stringify({ pinkward: "watchlist", players: [] }))).toBeUndefined()
    expect(importText([], JSON.stringify({ pinkward: "other", version: 1, players: [] }))).toBeUndefined()
    expect(importText([], "not json")).toBeUndefined()
  })
})

describe("WatchStore", () => {
  afterEach(() => vi.unstubAllGlobals())

  it.effect("keeps the list in localStorage with what was seen", () => {
    const cell = new Map<string, string>()
    vi.stubGlobal("localStorage", {
      getItem: (key: string) => cell.get(key) ?? null,
      setItem: (key: string, value: string) => void cell.set(key, value)
    })
    const list = [watched({ seen: seen(), last: seen({ at: 2_000 }) })]
    return Effect.gen(function*() {
      yield* WatchStore.use((s) => s.write(list))
      expect(JSON.parse(cell.get("pinkward.watchlist")!)).toMatchObject({ pinkward: "watchlist", version: 1 })
      expect(yield* WatchStore.use((s) => s.read)).toEqual(list)
    }).pipe(Effect.provide(WatchStoreLive))
  })

  it.effect("reads an empty list from a file of another version", () => {
    vi.stubGlobal("localStorage", {
      getItem: () => JSON.stringify({ pinkward: "watchlist", version: 2, players: [] }),
      setItem: () => undefined
    })
    return Effect.gen(function*() {
      expect(yield* WatchStore.use((s) => s.read)).toEqual([])
    }).pipe(Effect.provide(WatchStoreLive))
  })

  it.effect("ignores storage failures", () => {
    vi.stubGlobal("localStorage", {
      getItem: () => {
        throw new Error("storage off")
      },
      setItem: () => {
        throw new Error("storage full")
      }
    })
    return Effect.gen(function*() {
      yield* WatchStore.use((s) => s.write([watched()]))
      expect(yield* WatchStore.use((s) => s.read)).toEqual([])
    }).pipe(Effect.provide(WatchStoreLive))
  })
})

describe("watchlist", () => {
  it("toggles watched players and orders their ids", () => {
    const list = toggle([], "p2", "Two#2", 10)
    expect(isWatched(list, "p2")).toBe(true)
    expect(isWatched(list, "p1")).toBe(false)
    expect(toggle(list, "p2", "Two#2", 20)).toEqual([])
    expect(idsOf([watched({ puuid: "b" }), watched({ puuid: "a" })])).toBe("a,b")
  })

  it("starts a visit from what was last shown when the gap is long enough", () => {
    const last = seen({ at: 1_000 })
    const list = [watched({ last })]
    expect(startVisit(list, 1_000 + 30 * 60 * 1_000)).toBe(list)
    expect(startVisit(list, 1_000 + 30 * 60 * 1_000 + 1)).toEqual([watched({ seen: last, last })])
    const noLast = [watched()]
    expect(startVisit(noLast, 99_999)).toBe(noLast)
  })

  it("records what the screen showed as last, and says when nothing changed", () => {
    const p = player({
      games: 60,
      percentiles: { gold_diff_15: 72, cs_at_10: 55 },
      ratings: { overall: 64 }
    })
    const list = [watched({ last: seen() })]
    const next = observe(list, [p], "overall", 5_000)
    expect(next).toEqual([
      watched({
        last: seen({
          at: 5_000,
          games: 60,
          percentiles: { gold_diff_15: 72, cs_at_10: 55 },
          rating: 64
        })
      })
    ])
    expect(observe(next, [p], "overall", 6_000)).toBe(next)
  })

  it("marks everything seen and tells since when changes are measured", () => {
    const last = seen({ at: 2_000 })
    const list = [
      watched({ puuid: "p1", last }),
      watched({ puuid: "p2", seen: seen({ at: 1_500 }), last: seen({ at: 2_500 }) })
    ]
    expect(seenSince(list)).toBe(1_500)
    const marked = markSeen(list)
    expect(marked.every((w) => w.seen === w.last)).toBe(true)
    expect(seenSince(marked)).toBe(2_000)
    expect(seenSince([watched()])).toBeUndefined()
  })
})

describe("ladderLp", () => {
  it("puts divisions 100 LP apart up to Diamond, then LP above Master 0", () => {
    expect(ladderLp("IRON", "IV", 0)).toBe(0)
    expect(ladderLp("DIAMOND", "IV", 0)).toBe(2_400)
    expect(ladderLp("DIAMOND", "I", 99)).toBe(2_799)
    expect(ladderLp("GOLD", null, 50)).toBe(1_250)
    expect(ladderLp("MASTER", null, 0)).toBe(2_800)
    expect(ladderLp("MASTER", "I", 150)).toBe(2_950)
    expect(ladderLp("GRANDMASTER", null, 500)).toBe(3_300)
    expect(ladderLp("CHALLENGER", null, 1_000)).toBe(3_800)
    expect(ladderLp(null, "I", 10)).toBeNull()
    expect(ladderLp("MASTER", null, null)).toBeNull()
    expect(ladderLp("ARAM", null, 10)).toBeNull()
  })
})

describe("changesOf", () => {
  it("marks a player without anything seen as fresh", () => {
    expect(changesOf(watched(), player(), "overall", () => true)).toEqual({
      fresh: true,
      games: 0,
      lp: null,
      rating: null,
      roleFrom: null,
      moves: []
    })
  })

  it("reports games, LP, rating and the biggest percentile moves", () => {
    const w = watched({ seen: seen({ percentiles: { a: 50, b: 50, c: 50, d: 50, e: 50 }, rating: 60 }) })
    const p = player({
      games: 58,
      rank: "I",
      percentiles: { a: 60, b: 38, c: 52, d: 56, e: 80, new: 99 },
      ratings: { overall: 62.34 }
    })
    const c = changesOf(w, p, "overall", (m) => m !== "e")
    expect(c.fresh).toBe(false)
    expect(c.games).toBe(8)
    expect(c.lp).toBe(100)
    expect(c.rating).toBe(2.3)
    expect(c.roleFrom).toBeNull()
    expect(c.moves).toEqual([
      { metric: "b", before: 50, after: 38 },
      { metric: "a", before: 50, after: 60 },
      { metric: "d", before: 50, after: 56 }
    ])
  })

  it("stops comparing percentiles and rating when the role or the rating changes", () => {
    const w = watched({
      seen: seen({ role: "MIDDLE", ratingName: "laning", rating: 60, percentiles: { a: 50 } })
    })
    const p = player({
      main_role: "TOP",
      percentiles: { a: 90 },
      ratings: { overall: 70 }
    })
    const c = changesOf(w, p, "overall", () => true)
    expect(c.moves).toEqual([])
    expect(c.roleFrom).toBe("MIDDLE")
    expect(c.rating).toBeNull()
    expect(c.games).toBe(0)
    expect(c.lp).toBe(0)
  })
})
