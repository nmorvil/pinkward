import { describe, expect, it } from "@effect/vitest"
import { Option } from "effect"
import type { ApiRatingInfo } from "../data/api.ts"
import {
  AppRoute,
  compareRoute,
  DEFAULT_EXPLORE,
  EXPLORE,
  exploreOf,
  exploreRoute,
  FRESH_TABLE,
  href,
  metricOf,
  metricRoute,
  namesTable,
  periodOf,
  playerRoute,
  ratingOf,
  sameSearch,
  type Search,
  searchOf,
  tableAddress,
  tableOf
} from "./routes.ts"

// The browser router writes the routes in the fragment (`BrowserRouter.layerHash`).
AppRoute.setBase("#")

const parse = (url: string) => Option.getOrThrow(AppRoute.parse(url))
const search = (url: string): Search => {
  const route = parse(url)
  if (route._tag !== "Scouting") throw new Error(`not a table: ${url}`)
  return route.search
}

const rating = (name: string): ApiRatingInfo => ({
  rating: name,
  label: name,
  description: "",
  weights: { common: {}, roles: {} }
})
const RATINGS = [rating("laning"), rating("overall")]

describe("routes", () => {
  it("reads the addresses of the screens", () => {
    expect(parse("#/")._tag).toBe("Scouting")
    expect(parse("#/home")._tag).toBe("Home")
    expect(parse("#/player/abc-123")).toMatchObject({ _tag: "Player", params: { id: "abc-123" } })
    expect(parse("#/compare/a/b")).toMatchObject({ _tag: "Compare", params: { a: "a", b: "b" } })
    expect(parse("#/watch")._tag).toBe("Watch")
    expect(parse("#/explore")._tag).toBe("Explore")
    expect(parse("#/metric/gold_diff_15")).toMatchObject({ _tag: "Metric", params: { id: "gold_diff_15" } })
    expect(parse("#/kit")).toMatchObject({ _tag: "Page", params: { path: "kit" } })
    // Anything else shows the table.
    expect(parse("#/nothing-here")._tag).toBe("NotFound")
  })

  it("writes them back as before", () => {
    expect(href(playerRoute("abc"))).toBe("#/player/abc")
    expect(href(compareRoute("a", "b"))).toBe("#/compare/a/b")
    expect(href(metricRoute("gold_diff_15"))).toBe("#/metric/gold_diff_15")
    expect(href(AppRoute.Scouting())).toBe("#/")
    expect(href(EXPLORE)).toBe("#/explore")
    expect(href(AppRoute.Watch())).toBe("#/watch")
  })

  it("reads and writes an Explore address, keeping only what differs from the defaults", () => {
    const blank = parse("#/explore")
    expect(blank._tag).toBe("Explore")
    if (blank._tag !== "Explore") throw new Error("not explore")
    expect(exploreOf(blank.search)).toEqual(DEFAULT_EXPLORE)
    const custom = parse("#/explore?x=cs_per_min_10&y=kill_participation&role=jungle")
    expect(custom._tag).toBe("Explore")
    if (custom._tag !== "Explore") throw new Error("not explore")
    expect(exploreOf(custom.search)).toEqual({ x: "cs_per_min_10", y: "kill_participation", role: "JUNGLE", tier: "" })
    expect(href(exploreRoute({ ...DEFAULT_EXPLORE, role: "BOT" }))).toBe("#/explore?role=BOT")
    expect(href(exploreRoute({ x: "cs_per_min_10", y: "kill_participation", role: "SUPPORT", tier: "" }))).toBe(
      "#/explore?x=cs_per_min_10&y=kill_participation&role=SUPPORT"
    )
    expect(exploreOf({ role: "MIDDLE" }).role).toBe("MID")
    expect(exploreOf({ role: "gone" }).role).toBe(DEFAULT_EXPLORE.role)
    expect(href(exploreRoute({ ...DEFAULT_EXPLORE, tier: "MASTER" }))).toBe("#/explore?tier=MASTER")
    const floor = parse("#/explore?tier=DIAMOND&role=ALL")
    expect(floor._tag).toBe("Explore")
    if (floor._tag === "Explore") expect(exploreOf(floor.search)).toMatchObject({ role: "ALL", tier: "DIAMOND" })
  })

  it("reads and writes the Metric role search", () => {
    const route = parse("#/metric/gold_diff_15?role=JUNGLE")
    expect(route._tag).toBe("Metric")
    if (route._tag === "Metric") expect(metricOf(route.search)).toBe("JUNGLE")
    expect(href(metricRoute("gold_diff_15"))).toBe("#/metric/gold_diff_15")
    expect(href(metricRoute("gold_diff_15", "MID"))).toBe("#/metric/gold_diff_15")
    expect(href(metricRoute("gold_diff_15", "JUNGLE"))).toBe("#/metric/gold_diff_15?role=JUNGLE")
  })

  it("reads a table from an address, as the old links wrote it", () => {
    const s = search(
      "#/?period=7&cat=lane&rating=laning&sort=gold_diff_15&dir=asc&q=Tea&role=jungle&tracked=yes&champion=Naafiri&tier=MASTER,GRANDMASTER&lp=500-"
    )
    expect(namesTable(s)).toBe(true)
    expect(periodOf(s)).toBe("7")
    expect(tableOf(s)).toEqual({
      category: "lane",
      rating: "laning",
      sort: "gold_diff_15",
      dir: "asc",
      query: "Tea",
      filters: ["role=JUNGLE", "tracked=1", "champion=Naafiri", "tier=MASTER,GRANDMASTER", "lp=500-"]
    })
  })

  it("keeps a bare address apart, and an unknown period is the default", () => {
    expect(namesTable(search("#/"))).toBe(false)
    expect(periodOf(search("#/?period=99"))).toBe("30")
  })

  it("writes only what differs from a fresh table", () => {
    expect(Object.values(searchOf(FRESH_TABLE, "30", RATINGS)).every((v) => v === undefined)).toBe(true)
    const table = { ...FRESH_TABLE, rating: "overall", sort: "rating:overall", filters: ["lp=4000-", "role=MID"] }
    const s = searchOf(table, "7", RATINGS)
    expect(s).toMatchObject({ period: "7", rating: undefined, sort: undefined, role: "MID", lp: "4000-" })
    expect(href(AppRoute.Scouting({ search: s }))).toBe("#/?period=7&role=MID&lp=4000-")
  })

  it("round-trips a table through its address", () => {
    const table = {
      category: "combat",
      rating: "laning",
      sort: "games",
      dir: "asc" as const,
      query: "x y",
      filters: ["role=TOP", "tier=DIAMOND_I", "watch=1"]
    }
    const url = href(AppRoute.Scouting({ search: searchOf(table, "14", RATINGS) }))
    const back = search(url)
    expect(tableOf(back)).toEqual(table)
    expect(periodOf(back)).toBe("14")
    expect(sameSearch(back, searchOf(table, "14", RATINGS))).toBe(true)
  })

  it("picks the rating shown: the one asked when it exists, else the default", () => {
    expect(ratingOf({ ...FRESH_TABLE, rating: "laning" }, RATINGS)).toBe("laning")
    expect(ratingOf({ ...FRESH_TABLE, rating: "gone" }, RATINGS)).toBe("overall")
    expect(ratingOf(FRESH_TABLE, [])).toBe("")
  })
})

describe("the table's own address", () => {
  it("is never a bare #/, which the shell reads as a link back to the table as it was left", () => {
    expect(href(tableAddress(FRESH_TABLE, "30", []))).toBe("#/?period=30")
    expect(href(tableAddress(FRESH_TABLE, "7", []))).toBe("#/?period=7")
    expect(href(tableAddress({ ...FRESH_TABLE, query: "faker" }, "30", []))).toBe("#/?q=faker")
  })
})
