// The addresses of the application, in the URL's fragment (`#/player/<puuid>`): the routes of Effect UI's Router
// (`BrowserRouter.layerHash`, see `main.ts`). The scouting table writes its filters in the search of `#/`
// (`#/?period=7&role=JUNGLE&tier=MASTER,GRANDMASTER&lp=500-&champion=Naafiri&sort=gold_diff_15`): what differs from a
// fresh table, so that a link opens the same list.
import { Route } from "@effect/ui"
import { Schema } from "effect"
import { type ApiRatingInfo, PERIODS } from "../data/api.ts"
import { defaultRating } from "../data/derive.ts"
import { PLANE_TIERS } from "../data/plane.ts"
import type { Role } from "../ui/Lol.ts"
import { PAGES } from "./pages.ts"

const Param = Schema.optional(Schema.String)

/** The search of the scouting table, as written by `searchOf`: every field is optional. */
const ScoutingSearch = {
  period: Param,
  cat: Param,
  rating: Param,
  sort: Param,
  dir: Param,
  q: Param,
  role: Param,
  tracked: Param,
  champion: Param,
  tier: Param,
  lp: Param,
  watch: Param
}

/** The axes, role and tier floor of the Explore scatter, as written in the address. */
const ExploreSearch = {
  x: Param,
  y: Param,
  role: Param,
  tier: Param
}

/** A page of `pages.ts`: a path no other route takes falls through to `NotFound`. */
const PagePath = PAGES.length === 0 ? Schema.Never : Schema.Literals(PAGES.map((p) => p.path))

export const AppRoute = Route.union({
  Scouting: Route.make("/", { search: ScoutingSearch }),
  Home: Route.make("/home"),
  Explore: Route.make("/explore", { search: ExploreSearch }),
  Player: Route.make("/player/:id", { params: { id: Schema.String } }),
  Compare: Route.make("/compare/:a/:b", { params: { a: Schema.String, b: Schema.String } }),
  Metric: Route.make("/metric/:id", { params: { id: Schema.String }, search: { role: Param } }),
  Watch: Route.make("/watch"),
  Page: Route.make("/:path", { params: { path: PagePath } }),
  /** Anything else shows the scouting table. */
  NotFound: Route.make("/*")
})
export type AppRoute = typeof AppRoute.Type
export type Search = Extract<AppRoute, { readonly _tag: "Scouting" }>["search"]
export type ExploreSearch = Extract<AppRoute, { readonly _tag: "Explore" }>["search"]
export type MetricSearch = Extract<AppRoute, { readonly _tag: "Metric" }>["search"]

export const SCOUTING = AppRoute.Scouting()
export const HOME = AppRoute.Home()
export const EXPLORE = AppRoute.Explore({ search: {} })
export const WATCH = AppRoute.Watch()
export const playerRoute = (id: string) => AppRoute.Player({ params: { id } })
export const compareRoute = (a: string, b: string) => AppRoute.Compare({ params: { a, b } })
export const DEFAULT_METRIC_ROLE: Role = "MID"

export const metricRoute = (id: string, role?: Role) =>
  AppRoute.Metric({
    params: { id },
    search: role === undefined || role === DEFAULT_METRIC_ROLE ? {} : { role }
  })

export type ExploreRole = "ALL" | Role
export type TierFloor = "" | (typeof PLANE_TIERS)[number]

/** What the Explore scatter shows: two metrics, a role (or every role) and a minimum rank. */
export interface Explore {
  readonly x: string
  readonly y: string
  readonly role: ExploreRole
  readonly tier: TierFloor
}

export const DEFAULT_EXPLORE: Explore = { x: "gold_diff_15", y: "fight_damage_per_min", role: "ALL", tier: "" }
/** The metric the navigation opens: the scatter's default x. */
export const DEFAULT_METRIC = DEFAULT_EXPLORE.x

const ROLE_PARAM: Readonly<Record<string, Role>> = {
  TOP: "TOP",
  JUNGLE: "JUNGLE",
  MID: "MID",
  MIDDLE: "MID",
  BOT: "BOT",
  BOTTOM: "BOT",
  SUPPORT: "SUPPORT",
  UTILITY: "SUPPORT"
}

const roleParam = (raw: string | undefined): ExploreRole => {
  const value = (raw ?? "").toUpperCase()
  return value === "" || value === "ALL" ? "ALL" : ROLE_PARAM[value] ?? "ALL"
}

const tierParam = (raw: string | undefined): TierFloor => {
  const value = (raw ?? "").toUpperCase()
  return (PLANE_TIERS as ReadonlyArray<string>).includes(value) ? value as TierFloor : ""
}

export const exploreOf = (search: ExploreSearch): Explore => ({
  x: search.x === undefined || search.x === "" ? DEFAULT_EXPLORE.x : search.x,
  y: search.y === undefined || search.y === "" ? DEFAULT_EXPLORE.y : search.y,
  role: roleParam(search.role),
  tier: tierParam(search.tier)
})

/** The address of an Explore scatter: only what differs from the defaults. */
export const exploreRoute = (e: Explore) =>
  AppRoute.Explore({
    search: {
      x: e.x === DEFAULT_EXPLORE.x ? undefined : e.x,
      y: e.y === DEFAULT_EXPLORE.y ? undefined : e.y,
      role: e.role === DEFAULT_EXPLORE.role ? undefined : e.role,
      tier: e.tier === DEFAULT_EXPLORE.tier ? undefined : e.tier
    }
  })

/** The role of the Metric page, from its search. */
export const metricOf = (search: MetricSearch): Role => {
  const role = ROLE_PARAM[(search.role ?? "").toUpperCase()]
  return role === undefined ? DEFAULT_METRIC_ROLE : role
}
export const href = (route: AppRoute) => AppRoute.print(route)

/** A sheet or a comparison: the screens kept drawn, hidden, behind the table (see `App.ts`). */
export const isSheet = (route: AppRoute) => route._tag === "Player" || route._tag === "Compare"

// ---- The scouting table in the address -----------------------------------------------------------

export const DEFAULT_PERIOD = "30"
const FILTER_NAMES = ["role", "tracked", "champion", "tier", "lp", "watch"] as const

/** What the scouting table shows: its filters and sort. `rating` and `sort` are "" for the default ones. */
export interface Table {
  readonly category: string
  readonly rating: string
  readonly sort: string
  readonly dir: "asc" | "desc"
  readonly query: string
  /** `name=value`, in the order they were added. */
  readonly filters: ReadonlyArray<string>
}

export const FRESH_TABLE: Table = { category: "overview", rating: "", sort: "", dir: "desc", query: "", filters: [] }

/** The period an address asks for (an unknown one is the default). */
export const periodOf = (search: Search) =>
  (PERIODS as ReadonlyArray<string | undefined>).includes(search.period) ? search.period! : DEFAULT_PERIOD

/** Whether the address names a table at all: a bare `#/` keeps the one on screen. */
export const namesTable = (search: Search) => Object.values(search).some((v) => v !== undefined)

/** The table an address asks for. */
export const tableOf = (search: Search): Table => ({
  category: search.cat || "overview",
  rating: search.rating ?? "",
  sort: search.sort ?? "",
  dir: search.dir === "asc" ? "asc" : "desc",
  query: search.q ?? "",
  filters: FILTER_NAMES.flatMap((k) => {
    const raw = search[k]
    if (raw === undefined || raw === "") return []
    return [`${k}=${k === "role" ? raw.toUpperCase() : k === "tracked" || k === "watch" ? "1" : raw}`]
  })
})

/** The rating the table shows: the one asked when it exists, else the default one ("" without ratings). */
export const ratingOf = (table: Table, ratings: ReadonlyArray<ApiRatingInfo>) =>
  ratings.some((r) => r.rating === table.rating) ? table.rating : defaultRating(ratings) ?? ""

/** The sort a fresh table starts on: the rating, else the rank. */
export const defaultSort = (rating: string) => rating === "" ? "lp" : `rating:${rating}`

/** The address of a table: only what differs from a fresh one. */
export const searchOf = (table: Table, period: string, ratings: ReadonlyArray<ApiRatingInfo>): Search => {
  const rating = ratingOf(table, ratings)
  const q = table.query.trim()
  const filters = Object.fromEntries(
    table.filters.map((f) => [f.slice(0, f.indexOf("=")), f.slice(f.indexOf("=") + 1)])
  )
  return {
    period: period === DEFAULT_PERIOD ? undefined : period,
    cat: table.category === "overview" ? undefined : table.category,
    rating: table.rating === "" || table.rating === defaultRating(ratings) ? undefined : table.rating,
    sort: table.sort === "" || table.sort === defaultSort(rating) ? undefined : table.sort,
    dir: table.dir === "asc" ? "asc" : undefined,
    q: q === "" ? undefined : q,
    ...Object.fromEntries(FILTER_NAMES.map((k) => [k, filters[k]]))
  }
}

/**
 * The address the table writes for itself. Never a bare `#/`: the shell reads that as a link back to the table as it
 * was left (`App.ts`), so a table back to every default names its period.
 */
export const tableAddress = (table: Table, period: string, ratings: ReadonlyArray<ApiRatingInfo>) => {
  const search = searchOf(table, period, ratings)
  return AppRoute.Scouting({ search: namesTable(search) ? search : { ...search, period } })
}

/** Two searches are the same address. */
export const sameSearch = (a: Search, b: Search) =>
  (Object.keys(ScoutingSearch) as ReadonlyArray<keyof Search>).every((k) => (a[k] ?? "") === (b[k] ?? ""))
