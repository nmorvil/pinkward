import { describe, expect, it } from "@effect/vitest"
import type { ApiMetric, ApiMetricStat, ApiPlayer, ApiRatingInfo } from "./api.ts"
import {
  decimalsFor,
  defaultRating,
  entriesOf,
  parseUtc,
  pctOf,
  rankScore,
  ratingOn,
  ratingParts,
  rolesOf,
  scoutRow,
  splitId,
  spreadText,
  toDivision,
  toRole,
  toTier,
  valueText,
  weightsFor
} from "./derive.ts"

const player = (over: Partial<ApiPlayer> = {}): ApiPlayer => ({
  puuid: "p1",
  riot_id: "Clever Cricket#MOCK",
  main_role: "MIDDLE",
  tier: "DIAMOND",
  rank: "II",
  league_points: 42,
  games: 120,
  winrate: 0.55,
  tracked: false,
  percentiles: { gold_diff_15: 71 },
  ...over
})

const metric = (over: Partial<ApiMetric> = {}): ApiMetric => ({
  metric: "gold_diff_15",
  label: "Gold diff at 15",
  short: "GD@15",
  description: "",
  unit: "gold",
  category: "lane",
  grain: "match",
  direction: "higher",
  featured: true,
  ...over
})

const stat = (over: Partial<ApiMetricStat> = {}): ApiMetricStat => ({
  metric: "gold_diff_15",
  role: "MIDDLE",
  games: 40,
  avg_value: 312,
  stddev: 80,
  percentile: 71,
  reference_players: 300,
  ...over
})

const rating = (over: Partial<ApiRatingInfo> = {}): ApiRatingInfo => ({
  rating: "laning",
  label: "Laning",
  description: "",
  weights: { common: { gold_diff_15: 3, cs_at_10: 1 }, roles: { UTILITY: { vision: 2 } } },
  ...over
})

describe("derive", () => {
  it("splits a Riot ID at its last #", () => {
    expect(splitId("Clever Cricket#MOCK")).toEqual({ name: "Clever Cricket", tag: "MOCK" })
    expect(splitId("A#B#C")).toEqual({ name: "A#B", tag: "C" })
    expect(splitId("NoTag")).toEqual({ name: "NoTag", tag: "" })
  })

  it("maps the API's roles, tiers and divisions", () => {
    expect(toRole("MIDDLE")).toBe("MID")
    expect(toRole("UTILITY")).toBe("SUPPORT")
    expect(toRole(null)).toBeUndefined()
    expect(toRole("ARAM")).toBeUndefined()
    expect(toTier("CHALLENGER")).toBe("CHALLENGER")
    expect(toTier(null)).toBe("MASTER")
    expect(toDivision({ tier: "DIAMOND", rank: "II" })).toBe(2)
    expect(toDivision({ tier: "MASTER", rank: "I" })).toBeUndefined()
    expect(toDivision({ tier: "GOLD", rank: null })).toBeUndefined()
  })

  it("ranks by tier, then league points", () => {
    expect(rankScore(player({ tier: "MASTER", league_points: 0 }))).toBeGreaterThan(
      rankScore(player({ tier: "DIAMOND", league_points: 99 }))
    )
    expect(rankScore(player({ league_points: 50 }))).toBeGreaterThan(rankScore(player({ league_points: 40 })))
  })

  it("builds a scouting row, the champion's role first", () => {
    const row = scoutRow(player({ champion_role: "JUNGLE", champion_rating: 64, champion_games: 9 }), true)
    expect(row).toMatchObject({
      id: "p1",
      name: "Clever Cricket",
      tag: "MOCK",
      role: "JUNGLE",
      tier: "DIAMOND",
      division: 2,
      lp: 42,
      watched: true,
      ratings: {},
      championRating: 64,
      championGames: 9
    })
    expect(scoutRow(player()).role).toBe("MID")
  })

  it("picks overall as the default rating, else the first", () => {
    expect(defaultRating([rating(), rating({ rating: "overall" })])).toBe("overall")
    expect(defaultRating([rating()])).toBe("laning")
    expect(defaultRating([])).toBeUndefined()
  })

  it("reads a role's weights, else the common ones", () => {
    expect(weightsFor(rating(), "UTILITY")).toEqual({ vision: 2 })
    expect(weightsFor(rating(), "MIDDLE")).toEqual({ gold_diff_15: 3, cs_at_10: 1 })
  })

  it("lists a rating's parts, heaviest first, with the player's percentiles", () => {
    const parts = ratingParts(rating(), "MIDDLE", [metric()], [stat()])
    expect(parts).toEqual([
      { metric: "gold_diff_15", label: "GD@15", share: 0.75, pct: 71 },
      { metric: "cs_at_10", label: "cs_at_10", share: 0.25, pct: null }
    ])
  })

  it("finds a player's rating on a champion", () => {
    const all = [
      { rating: "laning", champion: null, games: 40, score: 61, coverage: 1 },
      { rating: "laning", champion: "Ahri", games: 12, score: 70, coverage: 1 }
    ]
    expect(ratingOn(all, "laning", "")?.score).toBe(61)
    expect(ratingOn(all, "laning", "Ahri")?.score).toBe(70)
    expect(ratingOn(all, "laning", "Zed")).toBeUndefined()
  })

  it("formats values with their unit and spread", () => {
    expect(decimalsFor(312)).toBe(0)
    expect(decimalsFor(12.3)).toBe(1)
    expect(decimalsFor(1.23)).toBe(2)
    expect(valueText(0.583, "%")).toBe("58.3%")
    expect(spreadText(-0.05, "%")).toBe("±5.00%")
  })

  it("hides a percentile without enough games", () => {
    expect(pctOf(80, 9)).toBeNull()
    expect(pctOf(80, 10)).toBe(80)
    expect(pctOf(null, 50)).toBeNull()
  })

  it("joins stats to the catalog, in its order, neutral metrics marked", () => {
    const es = entriesOf(
      [metric({ metric: "b", direction: "none" }), metric({ metric: "a" }), metric({ metric: "missing" })],
      [stat({ metric: "a" }), stat({ metric: "b", games: 3 })]
    )
    expect(es.map((e) => [e.m.metric, e.pct, e.neutral])).toEqual([["b", null, true], ["a", 71, false]])
  })

  it("keeps the roles played enough, the main one first", () => {
    expect(
      rolesOf([{ role: "TOP", games: 30 }, { role: "MIDDLE", games: 4 }, { role: "UTILITY", games: 3 }], "MIDDLE")
    ).toEqual(["MID", "TOP"])
  })

  it("reads the API's UTC timestamps", () => {
    expect(parseUtc("2026-12-13 17:32:49.146").toISOString()).toBe("2026-12-13T17:32:49.146Z")
  })
})
