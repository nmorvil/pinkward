// The application: shell (sidebar, top bar, command palette) and the router (hash).
// Screens are in `scouting.ts`, `player.ts`, `compare.ts`; data comes from `../data/api.ts`.
import { Component } from "@effect/ui"
import { Html, HtmlSubscription } from "@effect/ui/html"
import { Layer, Schema } from "effect"
import {
  type ApiChampionRef,
  type ApiPlayer,
  type ApiPlayerDetail,
  type ApiRatingInfo,
  type Catalog,
  type ChampionNames,
  EMPTY_CHAMPION_NAMES,
  PERIODS,
  player,
  type PlayerContext,
  playerContext,
  type PlayerQuery,
  players
} from "../data/api.ts"
import { API_ROLE, defaultRating, type ScoutRow, scoutRow, splitId, toRole } from "../data/derive.ts"
import { ApiError, errorText } from "../data/errors.ts"
import {
  exportText,
  idsOf,
  importText,
  isWatched,
  markSeen,
  observe,
  readWatchlist,
  startVisit,
  toggle,
  type Watchlist
} from "../data/watch.ts"
import { num, t } from "../i18n/index.ts"
import {
  type CommandItem,
  ErrorState,
  type Role,
  ROLES,
  Sidebar,
  type SidebarItem,
  type SidebarSection,
  Skeleton,
  Toasts,
  Topbar
} from "../ui/index.ts"
import { loadedScreen, type ScreenName } from "./lazy.ts"
import {
  type AppMsg,
  compareHash,
  detailKey,
  DismissToast,
  ExportWatch,
  Go,
  ImportWatch,
  listKey,
  LoadCatalog,
  LoadChampionNames,
  LoadChampions,
  LoadContext,
  LoadDetail,
  LoadDirectory,
  LoadList,
  LoadRatings,
  LoadScreen,
  LoadWatch,
  M,
  Msg,
  PAGE_SIZE,
  parseRoute,
  playerHash,
  Prefetch,
  ReadWatch,
  ReplaceUrl,
  SaveWatch,
  WATCH_HASH
} from "./msg.ts"
import { loadedPage, pageAt, PAGES } from "./pages.ts"
import { addFilter, Scouting } from "./scouting.ts"
import "./App.css"
import "../ui/CommandPalette.css"

const EMPTY_CATALOG: Catalog = { metrics: [], categories: [] }

const Model = Schema.Struct({
  hash: Schema.String,
  /** The last sheet or comparison shown: it stays drawn, hidden, while the table shows (see the view). */
  lastHash: Schema.String,
  error: Schema.NullOr(ApiError),
  catalog: Schema.Any,
  /** The most played players: the palette's list and the duo links (not the scouting table). */
  directory: Schema.Any,
  /** The pages of the scouting table loaded so far, and how many players match in all. */
  list: Schema.Any,
  total: Schema.Number,
  /** The number of the latest list request: an older answer is ignored. */
  seq: Schema.Number,
  /** What the rows shown answer for (`listKey`): while it is not the filters that are on, the table is dimmed. */
  listKey: Schema.String,
  loadingMore: Schema.Boolean,
  sort: Schema.String,
  dir: Schema.String,
  details: Schema.Record(Schema.String, Schema.Any),
  /** The detail key each player sheet shows: the last answer for the filters that are on. */
  shown: Schema.Record(Schema.String, Schema.String),
  contexts: Schema.Record(Schema.String, Schema.Any),
  /** The screen modules loaded on demand (`./lazy.ts`). */
  screens: Schema.Record(Schema.String, Schema.Boolean),
  /** The context key each sheet shows while the one for the period that is on is loading. */
  shownContext: Schema.Record(Schema.String, Schema.String),
  category: Schema.String,
  filters: Schema.Array(Schema.String),
  query: Schema.String,
  period: Schema.String,
  /** The champion pool of the sheet shows all its champions / the sheet shows 20 games instead of 10. */
  poolAll: Schema.Boolean,
  moreGames: Schema.Boolean,
  ratings: Schema.Any,
  /** The champions of the picker, and the rating the scouting table shows and sorts on. */
  champions: Schema.Any,
  /** The champions' display names (Community Dragon), empty until it answers. */
  championNames: Schema.Any,
  rating: Schema.String,
  role: Schema.String,
  champion: Schema.String,
  showAll: Schema.Boolean,
  palette: Schema.String,
  menu: Schema.Boolean,
  exporting: Schema.Boolean,
  /** The watchlist (`../data/watch.ts`), as kept in this browser. */
  watch: Schema.Any,
  /** The watched players the API has games of, over the longest period (null: not asked yet). */
  watchRows: Schema.Any,
  /** The message at the bottom of the screen: `{ key, text, tone }`, or null. */
  toast: Schema.Any
})
type Model = typeof Model.Type

// ---- What the model asks the server --------------------------------------------------------------

const roleFilter = (filters: ReadonlyArray<string>) => {
  const f = filters.find((x) => x.startsWith("role="))
  return f === undefined ? "" : (API_ROLE[f.slice(5) as Role] ?? "")
}

const filterValue = (filters: ReadonlyArray<string>, name: string) =>
  filters.find((x) => x.startsWith(`${name}=`))?.slice(name.length + 1) ?? ""

const championFilter = (filters: ReadonlyArray<string>) => filterValue(filters, "champion")

/** The sort a fresh table starts on: the rating, else the rank. */
const defaultSort = (m: Model) => m.rating === "" ? "lp" : `rating:${m.rating}`

/** The period the watchlist measures its changes over: the longest, where games add up. */
const LONGEST = PERIODS[PERIODS.length - 1]!

const listQuery = (m: Model) => {
  const [lpMin = "", lpMax = ""] = filterValue(m.filters, "lp").split("-")
  return {
    ...(m.filters.includes("watch=1") ? { ids: idsOf(m.watch as Watchlist) } : {}),
    period: m.period,
    role: roleFilter(m.filters),
    q: m.query.trim(),
    tracked: m.filters.includes("tracked=1"),
    champion: championFilter(m.filters),
    tier: filterValue(m.filters, "tier"),
    lp_min: lpMin,
    lp_max: lpMax,
    sort: m.sort === "" ? "lp" : m.sort,
    dir: m.dir === "asc" ? "asc" as const : "desc" as const
  }
}

// ---- The scouting table in the address ------------------------------------------------------------
// `#/?period=7&role=JUNGLE&tier=MASTER,GRANDMASTER&lp=500-&champion=Naafiri&sort=gold_diff_15`: what differs from a
// fresh table, so that a link opens the same list. Written in place (`ReplaceUrl`), read at start and when the
// browser comes back to such an address.

const DEFAULT_PERIOD = "30"
const FILTER_NAMES = ["role", "tracked", "champion", "tier", "lp"] as const

const scoutingHash = (m: Model) => {
  const ratings = m.ratings as ReadonlyArray<ApiRatingInfo>
  const parts: Array<[string, string]> = [
    ...(m.period === DEFAULT_PERIOD ? [] : [["period", m.period] as [string, string]]),
    ...(m.category === "overview" ? [] : [["cat", m.category] as [string, string]]),
    ...(m.rating === "" || m.rating === defaultRating(ratings) ? [] : [["rating", m.rating] as [string, string]]),
    ...(m.sort === "" || m.sort === defaultSort(m) ? [] : [["sort", m.sort] as [string, string]]),
    ...(m.dir === "asc" ? [["dir", "asc"] as [string, string]] : []),
    ...(m.query.trim() === "" ? [] : [["q", m.query.trim()] as [string, string]]),
    ...m.filters.map((f): [string, string] => [f.slice(0, f.indexOf("=")), f.slice(f.indexOf("=") + 1)])
  ]
  const enc = (x: string) => encodeURIComponent(x).replace(/%2C/g, ",")
  return parts.length === 0 ? "#/" : `#/?${parts.map(([k, v]) => `${k}=${enc(v)}`).join("&")}`
}

/** The table an address asks for, or nothing when it names none (`#/`). */
const fromHash = (hash: string) => {
  const at = hash.indexOf("?")
  if (at < 0) return undefined
  const p = new URLSearchParams(hash.slice(at + 1))
  const period = p.get("period") ?? ""
  return {
    period: (PERIODS as ReadonlyArray<string>).includes(period) ? period : DEFAULT_PERIOD,
    category: p.get("cat") || "overview",
    rating: p.get("rating") ?? "",
    sort: p.get("sort") ?? "",
    dir: p.get("dir") === "asc" ? "asc" : "desc",
    query: p.get("q") ?? "",
    filters: FILTER_NAMES.flatMap((k) => {
      const raw = p.get(k)
      if (raw === null || raw === "") return []
      const v = k === "role"
        ? raw.toUpperCase()
        : k === "tracked"
        ? "1"
        : raw
      return [`${k}=${v}`]
    })
  }
}

/** On the table, the address follows its filters. */
const urlFor = (m: Model) => parseRoute(m.hash).name === "scouting" ? [ReplaceUrl.make({ hash: scoutingHash(m) })] : []

/** The champions of the picker, for the period and the role filter of the table. */
const championsFor = (m: Model) => LoadChampions.make({ period: m.period, role: roleFilter(m.filters) })

/** The picker's champions follow the period and the role filter of the table. */
const championsIfChanged = (next: Model, prev: Model) =>
  next.period !== prev.period || roleFilter(next.filters) !== roleFilter(prev.filters) ? [championsFor(next)] : []

const listCommand = (m: Model, seq: number, offset: number) => {
  const q = listQuery(m)
  return LoadList.make({ seq, ...q, ids: q.ids ?? null, offset })
}

/** The rows of the watchlist screen, asked again behind the kept ones. Nothing to ask for an empty list. */
const watchCommands = (m: Model) => {
  const list = m.watch as Watchlist
  return parseRoute(m.hash).name !== "watch" || list.length === 0
    ? []
    : [LoadWatch.make({ ids: idsOf(list), period: LONGEST })]
}

/**
 * The list with what the watchlist screen shows now as last seen (the next visit measures from it). Only once the
 * ratings are known (the sort is set by their answer): a rating is part of what is seen.
 */
const observed = (m: Model): Model =>
  parseRoute(m.hash).name !== "watch" || m.watchRows === null || m.sort === ""
    ? m
    : { ...m, watch: observe(m.watch as Watchlist, m.watchRows as ReadonlyArray<ApiPlayer>, m.rating, Date.now()) }

/** The commands after the watchlist changed: written down, the table of watched players asked again. */
const watchChanged = (before: Model, next: Model, save = true) => {
  if (next.watch === before.watch) return { model: next, commands: [] }
  const ids = idsOf(next.watch as Watchlist)
  const relist = parseRoute(next.hash).name === "scouting" && next.filters.includes("watch=1") &&
    ids !== idsOf(before.watch as Watchlist)
  const model = relist ? relisted(next) : next
  // A player added comes with no row: the screen asks for them (a removed one just goes).
  const rows = (next.watchRows ?? []) as ReadonlyArray<ApiPlayer>
  const missing = (next.watch as Watchlist).some((w) => !rows.some((p) => p.puuid === w.puuid))
  return {
    model,
    commands: [
      ...(save ? [SaveWatch.make({ list: next.watch })] : []),
      ...(relist ? [listCommand(model, model.seq, 0)] : []),
      ...(missing ? watchCommands(model) : [])
    ]
  }
}

let toastSeq = 0
const toast = (text: string, tone: "ok" | "error") => {
  const key = `t${++toastSeq}`
  return { toast: { key, text, tone }, dismiss: DismissToast.make({ key }) }
}

/**
 * The model for a new list request: a new `seq`, and the first page at once when the cache holds it (the request
 * asks it again behind). Without it the rows shown stay, dimmed, until the answer.
 */
const relisted = (m: Model): Model => {
  const q = listQuery(m)
  const page = players({ ...q, limit: PAGE_SIZE, offset: 0 }).peek()
  return {
    ...m,
    seq: m.seq + 1,
    loadingMore: false,
    ...(page === undefined ? {} : { list: page.players, total: page.total, listKey: listKey(q) })
  }
}

interface Wanted {
  readonly lane: string
  readonly puuid: string
  readonly key: string
  readonly query: PlayerQuery
}

/** The screen the sheets are for: the route's, or on the table the one kept hidden (see the view). */
const sheetHash = (m: Model) => parseRoute(m.hash).name === "scouting" ? m.lastHash : m.hash

/** The sheets a screen shows: the player's with the filters, each compared player's by default. */
const wanted = (m: Model, hash = m.hash): ReadonlyArray<Wanted> => {
  const route = parseRoute(hash)
  const sheet = (lane: string, puuid: string, role: string, champion: string): Wanted => ({
    lane,
    puuid,
    key: detailKey(puuid, m.period, role, champion),
    query: { period: m.period, role, champion }
  })
  return route.name === "player"
    ? [sheet("player", route.id, m.role, m.champion)]
    : route.name === "compare"
    ? [sheet("a", route.a, "", ""), sheet("b", route.b, "", "")]
    : []
}

const contextKey = (m: Model, hash = m.hash) => {
  const route = parseRoute(hash)
  return route.name === "player" ? { puuid: route.id, key: `${route.id}|${m.period}` } : undefined
}

/**
 * The model with what the screen shows (or keeps hidden, `sheetHash`): the sheets and the context the model lacks are
 * taken from the cache when it holds them (no skeleton), and `shown` points at the sheets of the filters that are on.
 */
const withSheets = (m: Model): Model => {
  const hash = sheetHash(m)
  let details = m.details
  for (const w of wanted(m, hash)) {
    const hit = details[w.key] === undefined ? player(w.puuid, w.query).peek() : undefined
    if (hit !== undefined) details = { ...details, [w.key]: hit }
  }
  const c = contextKey(m, hash)
  const ctx = c !== undefined && m.contexts[c.key] === undefined
    ? playerContext(c.puuid, m.period).peek()
    : undefined
  const next: Model = {
    ...m,
    details,
    ...(c === undefined || ctx === undefined ? {} : {
      contexts: { ...m.contexts, [c.key]: ctx },
      shownContext: { ...m.shownContext, [c.puuid]: c.key }
    })
  }
  const shown = { ...next.shown }
  for (const w of wanted(next, hash)) if (next.details[w.key] !== undefined) shown[w.puuid] = w.key
  return { ...next, shown }
}

/**
 * The commands for what the screen needs: what the model does not have yet, and with `all` (a new screen) what it
 * has too, asked again behind what is shown (stale-while-revalidate, `../data/api.ts`).
 */
const loadsFor = (m: Model, all = false) => {
  const details = wanted(m).filter((w) => all || m.details[w.key] === undefined).map((w) =>
    LoadDetail.make({ lane: w.lane, puuid: w.puuid, ...w.query })
  )
  const c = contextKey(m)
  const context = c !== undefined && (all || m.contexts[c.key] === undefined)
    ? [LoadContext.make({ puuid: c.puuid, period: m.period })]
    : []
  return [...details, ...context]
}

/** The palette's screens: `go:<hash>`. */
const SCREEN_ITEMS = (): ReadonlyArray<CommandItem> => [
  { id: "go:#/", group: t("app.screens"), label: t("app.scouting"), icon: "users" },
  { id: `go:${WATCH_HASH}`, group: t("app.screens"), label: t("app.watch"), icon: "star" },
  ...PAGES.map((p): CommandItem => ({ id: `go:#/${p.path}`, group: t("app.screens"), label: p.label(), icon: p.icon }))
]

const itemsCache = new WeakMap<object, ReadonlyArray<CommandItem>>()
const playerItems = (players: ReadonlyArray<ApiPlayer>) => {
  let items = itemsCache.get(players)
  if (items === undefined) {
    itemsCache.set(
      players,
      items = players.map((p): CommandItem => ({
        id: `player:${p.puuid}`,
        group: t("app.players"),
        label: p.riot_id,
        sub: ROLES.find((r) => r.role === toRole(p.main_role))?.label ?? "",
        icon: "user"
      }))
    )
  }
  return items
}

const championCache = new WeakMap<object, ReadonlyArray<CommandItem>>()
/** The picker's list: "All champions" first when a champion is already chosen. */
const championItems = (champions: ReadonlyArray<ApiChampionRef>, chosen: boolean): ReadonlyArray<CommandItem> => {
  let items = championCache.get(champions)
  if (items === undefined) {
    championCache.set(
      champions,
      items = champions.map((c): CommandItem => ({
        id: `champion:${c.alias}`,
        group: t("scouting.champion"),
        label: c.name,
        ...(c.games === undefined ? {} : { sub: t("scouting.champion.games", { n: num(c.games) }) }),
        icon: "user"
      }))
    )
  }
  return chosen
    ? [{ id: "champion:", group: t("scouting.champion"), label: t("scouting.champion.all"), icon: "x" }, ...items]
    : items
}

/** The hash of a sheet or a comparison, else "" (the table, the kit). */
const screenOf = (hash: string) => {
  const name = parseRoute(hash).name
  return name === "player" || name === "compare" ? hash : ""
}

/** The screen module a route needs, when it is not the scouting table (always loaded). */
const screenNameOf = (hash: string): ScreenName | undefined => {
  const route = parseRoute(hash)
  return route.name === "scouting" ? undefined : route.name === "page" ? `page:${route.path}` : route.name
}

const loadScreenNamed = (name: ScreenName | undefined, screens: Readonly<Record<string, boolean>>) =>
  name === undefined || screens[name] === true ? [] : [LoadScreen.make({ screen: name })]

const loadScreenFor = (hash: string, screens: Readonly<Record<string, boolean>>) =>
  loadScreenNamed(screenNameOf(hash), screens)

const rowsCache = new WeakMap<object, { readonly watch: Watchlist; readonly rows: ReadonlyArray<ScoutRow> }>()
/** The rows of a page, with their stars: built again only when the page or the watchlist changes. */
const rowsOf = (players: ReadonlyArray<ApiPlayer>, watch: Watchlist) => {
  const hit = rowsCache.get(players)
  if (hit !== undefined && hit.watch === watch) return hit.rows
  const ids = new Set(watch.map((w) => w.puuid))
  const rows = players.map((p) => scoutRow(p, ids.has(p.puuid)))
  rowsCache.set(players, { watch, rows })
  return rows
}

// A parked screen (see the view) must not keep or take the focus, nor be read: `inert`, and the focus left in it (the
// row clicked) goes. Both make the browser compute styles and layout at once: done once the switch is on screen, not
// in the frame that shows it. A screen is parked by a class change, or added parked (drawn ahead, see `Prerender`):
// the classes of the whole document are watched, the children only of the place of the screens.
if (typeof document !== "undefined") {
  let pending = false
  let place: Element | null = null
  const screens = new MutationObserver(() => schedule())
  const settle = () => {
    pending = false
    const next = document.querySelector(".app-main")
    if (next !== place) {
      screens.disconnect()
      if (next !== null) screens.observe(next, { childList: true })
      place = next
    }
    const focused = document.activeElement
    if (focused instanceof HTMLElement && focused.closest(".app-body.parked") !== null) focused.blur()
    for (const body of document.querySelectorAll(".app-main > .app-body")) {
      const parked = body.classList.contains("parked")
      if (body.hasAttribute("inert") !== parked) body.toggleAttribute("inert", parked)
    }
  }
  const schedule = () => {
    if (pending) return
    pending = true
    requestAnimationFrame(() => setTimeout(settle))
  }
  new MutationObserver((records) => {
    if (records.some((r) => (r.target as Element).classList.contains("app-body"))) schedule()
  }).observe(document, { subtree: true, attributeFilter: ["class"] })
  addEventListener("hashchange", schedule)
  addEventListener("load", schedule)
}

// The screens as `h.lazy` builds them: from their inputs only, so that a screen whose inputs did not change (the
// hidden one, mostly) is neither built nor patched.
const scoutingScreen = (
  h: Html.H<AppMsg>,
  list: ReadonlyArray<ApiPlayer> | null,
  total: number,
  catalog: Catalog | null,
  ratings: ReadonlyArray<ApiRatingInfo>,
  rating: string,
  championNames: ChampionNames,
  category: string,
  filters: ReadonlyArray<string>,
  query: string,
  period: string,
  sort: string,
  dir: string,
  loadingMore: boolean,
  watch: Watchlist
) =>
  h.div.class("app-page scouting fill").children(Scouting(h, {
    rows: list === null ? [] : rowsOf(list, watch),
    total,
    catalog: catalog?.metrics ?? [],
    categories: catalog?.categories ?? [],
    ratings,
    rating,
    championNames,
    category,
    filters,
    query,
    period,
    sort: { key: sort, desc: dir === "desc" },
    loading: list === null || catalog === null,
    loadingMore,
    watched: watch.length
  }))

const playerScreen = (
  h: Html.H<AppMsg>,
  _id: string,
  render: typeof import("./player.ts").PlayerScreen,
  detail: ApiPlayerDetail,
  pending: boolean,
  context: PlayerContext | undefined,
  catalog: Catalog,
  ratings: ReadonlyArray<ApiRatingInfo>,
  period: string,
  role: string,
  champion: string,
  poolAll: boolean,
  moreGames: boolean,
  exporting: boolean,
  directory: ReadonlyArray<ApiPlayer>,
  watched: boolean,
  championNames: ChampionNames
) =>
  h.div.class("app-page player").children(render(h, {
    detail,
    pending,
    context,
    catalog: catalog.metrics,
    categories: catalog.categories,
    ratings,
    period,
    role,
    champion,
    poolAll,
    moreGames,
    exporting,
    tracked: new Set(directory.filter((p) => p.tracked).map((p) => p.puuid)),
    watched,
    championNames
  }))

const compareScreen = (
  h: Html.H<AppMsg>,
  _hash: string,
  render: typeof import("./compare.ts").CompareScreen,
  a: ApiPlayerDetail | undefined,
  b: ApiPlayerDetail | undefined,
  catalog: Catalog,
  ratings: ReadonlyArray<ApiRatingInfo>,
  showAll: boolean,
  championNames: ChampionNames
) =>
  h.div.class("app-page compare").children(
    render(h, {
      a,
      b,
      catalog: catalog.metrics,
      categories: catalog.categories,
      ratings,
      showAll,
      championNames
    }) as never
  )

const watchScreen = (
  h: Html.H<AppMsg>,
  list: Watchlist,
  render: typeof import("./watch.ts").WatchScreen,
  rows: ReadonlyArray<ApiPlayer> | null,
  catalog: Catalog,
  rating: string
) => h.div.class("app-page watch fill").children(render(h, { list, players: rows, catalog: catalog.metrics, rating }))

/** The sidebar entries of the pages of a section. */
const pageItems = (section: "main" | "library", route: ReturnType<typeof parseRoute>): ReadonlyArray<SidebarItem> =>
  PAGES.filter((p) => p.section === section).map((p) => ({
    key: p.path,
    label: p.label(),
    icon: p.icon,
    href: `#/${p.path}`,
    active: route.name === "page" && route.path === p.path
  }))

const AppBase = Html.component({ name: "App", model: Model, message: Msg }).make({
  init: ($) => {
    const hash = location.hash
    const asked = parseRoute(hash).name === "scouting" ? fromHash(hash) : undefined
    const kept = readWatchlist()
    const watch = startVisit(kept, Date.now())
    const base: Model = {
      hash,
      lastHash: screenOf(hash),
      error: null,
      catalog: null,
      directory: null,
      list: null,
      total: 0,
      seq: 1,
      listKey: "",
      loadingMore: false,
      // Decided once the ratings are known: the default rating, else the rank.
      sort: "",
      dir: "desc",
      details: {},
      shown: {},
      contexts: {},
      shownContext: {},
      screens: {},
      category: "overview",
      filters: [],
      query: "",
      period: "30",
      poolAll: false,
      moreGames: false,
      ratings: [],
      champions: [],
      championNames: EMPTY_CHAMPION_NAMES,
      rating: "",
      role: "",
      champion: "",
      showAll: false,
      palette: "",
      menu: false,
      exporting: false,
      watch,
      watchRows: null,
      toast: null
    }
    const model: Model = asked === undefined ? base : { ...base, ...asked }
    return $.set(model).run(
      ...(watch === kept ? [] : [SaveWatch.make({ list: watch })]),
      ...watchCommands(model),
      ...loadScreenFor(model.hash, model.screens),
      LoadCatalog.make({}),
      LoadRatings.make({}),
      LoadChampionNames.make({}),
      championsFor(model),
      LoadDirectory.make({ period: model.period }),
      // A sort in the address: the list need not wait for the ratings to choose one.
      ...(model.sort === "" ? [] : [listCommand(model, model.seq, 0)]),
      ...loadsFor(model, true)
    )
  },
  update: {
    Navigated: ($, { hash }) => {
      // Back on the table, the sheet left stays as it is (hidden, see the view): its filters are reset when a sheet
      // is opened, so that drawing it again costs nothing when it is the same one, untouched.
      const sheet = screenOf(hash)
      const reset: Model = {
        ...$.model,
        hash,
        menu: false,
        palette: "",
        exporting: false,
        error: null,
        ...(sheet === ""
          ? {}
          : { lastHash: sheet, poolAll: false, moreGames: false, role: "", champion: "", showAll: false, shown: {} })
      }
      // An address naming a table (a link, the browser's back) sets its filters; a bare `#/` keeps those that are on.
      const asked = parseRoute(hash).name === "scouting" ? fromHash(hash) : undefined
      const named: Model | undefined = asked === undefined || hash === scoutingHash(reset) ? undefined : {
        ...reset,
        ...asked,
        rating: asked.rating || (defaultRating(reset.ratings as ReadonlyArray<ApiRatingInfo>) ?? "")
      }
      const wanted: Model = named === undefined ? reset : { ...named, sort: named.sort || defaultSort(named) }
      // Back on the table after a change made elsewhere (the period): its rows are asked for the filters that are on.
      const relist = parseRoute(hash).name === "scouting" && wanted.list !== null &&
        wanted.listKey !== listKey(listQuery(wanted))
      const next = withSheets(relist ? relisted(wanted) : wanted)
      return $.set(next).run(
        ...loadScreenFor(next.hash, next.screens),
        ...(relist ? [listCommand(next, next.seq, 0)] : []),
        ...(next.period === $.model.period ? [] : [LoadDirectory.make({ period: next.period })]),
        ...championsIfChanged(next, $.model),
        ...urlFor(next),
        ...loadsFor(next, true),
        ...watchCommands(next)
      )
    },
    LoadedCatalog: ($, { catalog }) => $.evolve({ catalog }),
    LoadedDirectory: ($, { players }) => $.evolve({ directory: players }),
    LoadedList: ($, { key, offset, players, seq, total }) => {
      if (seq !== $.model.seq || (offset === 0 && players === $.model.list && key === $.model.listKey)) return $.model
      const before = ($.model.list ?? []) as ReadonlyArray<ApiPlayer>
      // A page comes twice when the kept one is shown first: it replaces its own rows, never adds them again.
      return $.evolve({
        list: offset === 0 ? players : [...before.slice(0, offset), ...(players as ReadonlyArray<ApiPlayer>)],
        listKey: key,
        total,
        loadingMore: false
      })
    },
    LoadedDetail: ($, { detail, key }) =>
      $.model.details[key] === detail
        ? $.model
        : $.set(withSheets({ ...$.model, details: { ...$.model.details, [key]: detail }, error: null })),
    LoadedRatings: ($, { ratings }) => {
      // The ratings are known: the table starts on the default one (the list waited for this answer).
      // A rating named by the address stays, when it exists.
      const all = ratings as ReadonlyArray<ApiRatingInfo>
      const rating = all.some((r) => r.rating === $.model.rating) ? $.model.rating : defaultRating(all) ?? ""
      const first = $.model.sort === ""
      const next: Model = {
        ...$.model,
        ratings,
        rating,
        sort: first ? (rating === "" ? "lp" : `rating:${rating}`) : $.model.sort,
        seq: first ? $.model.seq + 1 : $.model.seq
      }
      const seen = observed(next)
      return $.evolve({ ratings, rating: next.rating, sort: next.sort, seq: next.seq, watch: seen.watch }).run(
        ...(first ? [listCommand(next, next.seq, 0)] : []),
        ...(seen.watch === next.watch ? [] : [SaveWatch.make({ list: seen.watch })])
      )
    },
    LoadedChampions: ($, { champions }) => $.evolve({ champions }),
    LoadedChampionNames: ($, { names }) =>
      $.model.championNames === names ? $.model : $.evolve({ championNames: names }),
    LoadedContext: ($, { context, key }) => {
      if ($.model.contexts[key] === context) return $.model
      const [puuid = "", period] = key.split("|")
      return $.evolve({
        contexts: (c) => ({ ...c, [key]: context }),
        ...(period === $.model.period ? { shownContext: (s) => ({ ...s, [puuid]: key }) } : {})
      })
    },
    LoadedScreen: ($, { screen }) =>
      $.model.screens[screen] === true
        ? $.model
        : $.evolve({ screens: (s) => ({ ...s, [screen]: true }) }),
    FailedLoad: ($, { error }) => $.evolve({ error, loadingMore: false }),
    Retried: ($) => {
      const route = parseRoute($.model.hash)
      const next: Model = { ...$.model, error: null }
      return $.evolve({ error: null }).run(
        ...(route.name === "scouting" ? [listCommand(next, next.seq, 0)] : []),
        LoadCatalog.make({}),
        LoadDirectory.make({ period: next.period }),
        ...loadsFor(next)
      )
    },
    Typed: ($, { value }) => {
      const next = relisted({ ...$.model, query: value })
      return $.set(next).run(listCommand(next, next.seq, 0), ...urlFor(next))
    },
    PickedCategory: ($, { value }) => {
      // The sort goes back to the rank: the sorted metric may not be a column of the new category.
      const sort = defaultSort($.model)
      const next = relisted({ ...$.model, category: value, sort, dir: "desc" })
      return $.set(next).run(listCommand(next, next.seq, 0), ...urlFor(next))
    },
    PickedRating: ($, { value }) => {
      const next = relisted({ ...$.model, rating: value, sort: `rating:${value}`, dir: "desc" })
      return $.set(next).run(listCommand(next, next.seq, 0), ...urlFor(next))
    },
    PickedPeriod: ($, { value }) => {
      const scouting = parseRoute($.model.hash).name === "scouting"
      // The sheet kept hidden behind the table is for the other period: dropped rather than drawn again, hidden.
      const base: Model = { ...$.model, period: value, ...(scouting ? { lastHash: "" } : {}) }
      const next = withSheets(scouting ? relisted(base) : base)
      return $.set(next).run(
        ...(scouting ? [listCommand(next, next.seq, 0)] : []),
        LoadDirectory.make({ period: value }),
        ...championsIfChanged(next, $.model),
        ...urlFor(next),
        ...loadsFor(next, true)
      )
    },
    AddedFilter: ($, { value }) => {
      const name = value.slice(0, value.indexOf("="))
      const empty = value.endsWith("=") || value === "lp=-"
      const filters = empty
        ? $.model.filters.filter((x) => !x.startsWith(`${name}=`))
        : addFilter($.model.filters, value)
      const next = relisted({ ...$.model, filters })
      return $.set(next).run(
        listCommand(next, next.seq, 0),
        ...championsIfChanged(next, $.model),
        ...urlFor(next)
      )
    },
    RemovedFilter: ($, { key }) => {
      const next = relisted({ ...$.model, filters: $.model.filters.filter((x) => x !== key) })
      return $.set(next).run(
        listCommand(next, next.seq, 0),
        ...championsIfChanged(next, $.model),
        ...urlFor(next)
      )
    },
    ClearedFilters: ($) => {
      const next = relisted({ ...$.model, filters: [] })
      return $.set(next).run(
        listCommand(next, next.seq, 0),
        ...championsIfChanged(next, $.model),
        ...urlFor(next)
      )
    },
    SortedBy: ($, { desc, key }) => {
      const next = relisted({ ...$.model, sort: key, dir: desc ? "desc" : "asc" })
      return $.set(next).run(listCommand(next, next.seq, 0), ...urlFor(next))
    },
    LoadMore: ($) => {
      const have = (($.model.list ?? []) as ReadonlyArray<ApiPlayer>).length
      // Not while the rows shown answer older filters: the next page would follow rows of another list.
      const stale = $.model.listKey !== listKey(listQuery($.model))
      if ($.model.loadingMore || $.model.list === null || stale || have >= $.model.total) return $.model
      return $.evolve({ loadingMore: true }).run(listCommand($.model, $.model.seq, have))
    },
    OpenedRow: ($, { id }) => $.run(Go.make({ hash: playerHash(id) })),
    // What is already in the cache is not asked again (`prefetchPlayer`): the sheet is still drawn ahead.
    HoveredRow: ($, { id }) =>
      $.model.lastHash === playerHash(id)
        ? $.model
        : $.run(
          ...loadScreenFor(playerHash(id), $.model.screens),
          Prefetch.make({ puuid: id, period: $.model.period })
        ),
    Prerender: ($, { period, puuid }) => {
      // The sheet of the row the pointer rests on, its data kept: drawn now, hidden, so that the click only shows it.
      const m = $.model
      const hash = playerHash(puuid)
      if (
        parseRoute(m.hash).name !== "scouting" || period !== m.period || m.lastHash === hash || m.palette !== "" ||
        m.menu || m.error !== null
      ) return m
      const next = withSheets({
        ...m,
        lastHash: hash,
        poolAll: false,
        moreGames: false,
        role: "",
        champion: "",
        showAll: false,
        exporting: false,
        shown: {}
      })
      return next.shown[puuid] === undefined || next.contexts[`${puuid}|${period}`] === undefined ? m : $.set(next)
    },
    ToggledPool: ($) => $.evolve({ poolAll: !$.model.poolAll }),
    ToggledGames: ($) => $.evolve({ moreGames: !$.model.moreGames }),
    PickedRole: ($, { value }) => {
      const next = withSheets({ ...$.model, role: value, champion: "" })
      return $.set(next).run(...loadsFor(next, true))
    },
    PickedChampion: ($, { value }) => {
      const next = withSheets({ ...$.model, champion: value })
      return $.set(next).run(...loadsFor(next, true))
    },
    ToggledAllMetrics: ($) => $.evolve({ showAll: !$.model.showAll }),
    OpenedPalette: ($, { mode }) =>
      $.evolve({ palette: mode, menu: false }).run(
        ...loadScreenNamed("palette", $.model.screens),
        ...(mode === "champion" ? [championsFor($.model)] : []),
        ...(mode === "vs" ? loadScreenNamed("compare", $.model.screens) : [])
      ),
    ClosedPalette: ($) => $.evolve({ palette: "" }),
    PickedCommand: ($, { id }) => {
      const route = parseRoute($.model.hash)
      const mode = $.model.palette
      const picked = id.startsWith("player:") ? id.slice(7) : ""
      const hash = id.startsWith("go:")
        ? id.slice("go:".length)
        : mode === "vs" && route.name === "player"
        ? compareHash(route.id, picked)
        : mode === "a" && route.name === "compare"
        ? compareHash(picked, route.b)
        : mode === "b" && route.name === "compare"
        ? compareHash(route.a, picked)
        : playerHash(picked)
      // "champion:<alias>" sets the champion filter of the scouting table, "champion:" removes it.
      const alias = id.slice("champion:".length)
      const others = $.model.filters.filter((f) => !f.startsWith("champion="))
      const filters = alias === "" ? others : [...others, `champion=${alias}`]
      if (mode !== "champion") return $.evolve({ palette: "" }).run(Go.make({ hash }))
      const next = relisted({ ...$.model, palette: "", filters })
      return $.set(next).run(listCommand(next, next.seq, 0), ...urlFor(next))
    },
    OpenedMenu: ($) => $.evolve({ menu: true }),
    ClosedMenu: ($) => $.evolve({ menu: false }),
    OpenedExport: ($) => $.evolve({ exporting: true }),
    ClosedExport: ($) => $.evolve({ exporting: false }),
    ToggledWatch: ($, { puuid, riotId }) => {
      const r = watchChanged($.model, {
        ...$.model,
        watch: toggle($.model.watch as Watchlist, puuid, riotId, Date.now())
      })
      return $.set(r.model).run(...r.commands)
    },
    LoadedWatch: ($, { key, players }) => {
      if (key !== idsOf($.model.watch as Watchlist) || players === $.model.watchRows) return $.model
      const next = observed({ ...$.model, watchRows: players })
      return $.set(next).run(...(next.watch === $.model.watch ? [] : [SaveWatch.make({ list: next.watch })]))
    },
    // Another tab may have changed the list: the window coming back reads it again.
    FocusedWindow: ($) => $.run(ReadWatch.make({})),
    LoadedWatchlist: ($, { list }) => {
      if (JSON.stringify(list) === JSON.stringify($.model.watch)) return $.model
      // Read from the storage: nothing to write back.
      const r = watchChanged($.model, { ...$.model, watch: list }, false)
      return $.set(r.model).run(...r.commands)
    },
    MarkedSeen: ($) => {
      const watch = markSeen($.model.watch as Watchlist)
      return $.evolve({ watch }).run(SaveWatch.make({ list: watch }))
    },
    ExportedWatch: ($) =>
      $.run(ExportWatch.make({ text: exportText($.model.watch as Watchlist), filename: "pinkward-watchlist.json" })),
    PickedImport: ($, { file }) => file instanceof File ? $.run(ImportWatch.make({ file })) : $.model,
    ImportedWatch: ($, { text }) => {
      const result = importText($.model.watch as Watchlist, text)
      if (result === undefined) {
        const tt = toast(t("watch.importFailed"), "error")
        return $.evolve({ toast: tt.toast }).run(tt.dismiss)
      }
      const tt = toast(t("watch.imported", { n: num(result.added) }), "ok")
      const r = watchChanged($.model, { ...$.model, watch: result.list, toast: tt.toast })
      return $.set(r.model).run(...r.commands, tt.dismiss)
    },
    FailedImport: ($) => {
      const tt = toast(t("watch.importFailed"), "error")
      return $.evolve({ toast: tt.toast }).run(tt.dismiss)
    },
    ClosedToast: ($, { key }) =>
      ($.model.toast as { key: string } | null)?.key === key ? $.evolve({ toast: null }) : $.model,
    Ignored: ($) => $.model
  },
  subscriptions: () => [
    HtmlSubscription.onDocument(
      "keydown",
      (
        { ctrl, key, meta }
      ) => ((ctrl || meta) && key.toLowerCase() === "k" ? M.OpenedPalette({ mode: "go" }) : undefined),
      { preventDefault: true }
    ),
    HtmlSubscription.onWindow("focus", () => M.FocusedWindow()),
    // `main.ts` turns `hashchange` into this event: the router has no other source.
    HtmlSubscription.onCustomEvent(
      "app:route",
      ({ detail }) => (typeof detail === "string" ? M.Navigated({ hash: detail }) : undefined)
    )
  ],
  view: (h, model) => {
    const route = parseRoute(model.hash)
    if (route.name === "page" && pageAt(route.path)?.bare === true) {
      const view = loadedPage(route.path)
      return h.div.class("kit-shell").children(
        view === undefined ? false : view(h),
        h.footer.class("app-legal").children(t("legal.riot"))
      )
    }
    const catalog = (model.catalog ?? EMPTY_CATALOG) as Catalog
    const directory = (model.directory ?? []) as ReadonlyArray<ApiPlayer>
    const list = model.list as ReadonlyArray<ApiPlayer> | null
    const shownDetail = (id: string) => {
      const key = model.shown[id]
      return key === undefined ? undefined : model.details[key] as ApiPlayerDetail | undefined
    }
    const nameOf = (id: string) => {
      const d = shownDetail(id)
      return d === undefined ? "…" : splitId(d.riot_id).name
    }
    const watch = model.watch as Watchlist
    const sections: ReadonlyArray<SidebarSection> = [
      {
        items: [
          {
            key: "scouting",
            label: t("app.scouting"),
            icon: "users",
            href: "#/",
            active: route.name !== "watch" && route.name !== "page"
          },
          {
            key: "watch",
            label: t("app.watch"),
            icon: "star",
            href: WATCH_HASH,
            active: route.name === "watch",
            ...(watch.length === 0 ? {} : { count: watch.length })
          },
          ...pageItems("main", route)
        ]
      },
      { label: t("app.library"), items: pageItems("library", route) }
    ]
    const crumbs = route.name === "scouting"
      ? [{ label: t("app.scouting") }]
      : route.name === "watch"
      ? [{ label: t("app.watch") }]
      : route.name === "page"
      ? [{ label: pageAt(route.path)?.label() ?? "" }]
      : route.name === "player"
      ? [{ label: t("app.scouting"), href: "#/" }, { label: nameOf(route.id) }]
      : [{ label: t("app.scouting"), href: "#/" }, {
        label: t("compare.title", { a: nameOf(route.a), b: nameOf(route.b) })
      }]
    const failed = model.error !== null
    // The rows shown answer older filters: they stay, dimmed past a delay, until the new ones arrive.
    const stale = route.name === "scouting" && list !== null && model.listKey !== listKey(listQuery(model))
    const onTable = route.name === "scouting" && !failed
    // The other screen: the route's, else the last one left. Each screen keeps its own scroll area, both in the same
    // place (`App.css`): the one not shown is hidden, not removed, so going back and forth only shows it again, without
    // building or even laying it out again. `h.lazy`: a hidden screen whose inputs do not change is not rendered.
    const other = failed ? "error" : route.name === "scouting" ? model.lastHash : model.hash
    const otherRoute = parseRoute(other)
    const body = failed
      ? h.div.class("app-page error").children(
        ErrorState(h, { message: errorText(model.error!), onRetry: M.Retried() })
      )
      : otherRoute.name === "player"
      ? (() => {
        const detail = shownDetail(otherRoute.id)
        const player = loadedScreen("player")
        return detail === undefined || model.catalog === null || player === undefined
          ? h.div.class("app-page player").children(Skeleton(h, { lines: 6 }))
          : h.lazy(
            playerScreen,
            otherRoute.id,
            player.PlayerScreen,
            detail,
            model.details[detailKey(otherRoute.id, model.period, model.role, model.champion)] === undefined,
            (model.contexts[`${otherRoute.id}|${model.period}`] ??
              model.contexts[model.shownContext[otherRoute.id] ?? ""]) as PlayerContext | undefined,
            catalog,
            model.ratings as ReadonlyArray<ApiRatingInfo>,
            model.period,
            model.role,
            model.champion,
            model.poolAll,
            model.moreGames,
            model.exporting,
            directory,
            isWatched(watch, otherRoute.id),
            model.championNames as ChampionNames
          )
      })()
      : otherRoute.name === "watch"
      ? (() => {
        const watchModule = loadedScreen("watch")
        return watchModule === undefined
          ? h.div.class("app-page watch fill").children(Skeleton(h, { lines: 6 }))
          : h.lazy(
            watchScreen,
            watch,
            watchModule.WatchScreen,
            model.watchRows as ReadonlyArray<ApiPlayer> | null,
            catalog,
            model.rating
          )
      })()
      : otherRoute.name === "page"
      ? (() => {
        const view = loadedPage(otherRoute.path)
        return h.div.class("app-page").children(view === undefined ? Skeleton(h, { lines: 6 }) : view(h))
      })()
      : otherRoute.name === "compare"
      ? (() => {
        const compareModule = loadedScreen("compare")
        return compareModule === undefined
          ? h.div.class("app-page compare").children(Skeleton(h, { lines: 6 }))
          : h.lazy(
            compareScreen,
            other,
            compareModule.CompareScreen,
            shownDetail(otherRoute.a),
            shownDetail(otherRoute.b),
            catalog,
            model.ratings as ReadonlyArray<ApiRatingInfo>,
            model.showAll,
            model.championNames as ChampionNames
          )
      })()
      : false
    const hidden = (shown: boolean) => shown ? "app-body" : "app-body parked"
    const palette = model.palette
    return h.div.class("app").children(
      Sidebar(h, { brand: "Pinkward", sections, open: model.menu, onClose: M.ClosedMenu() }),
      h.div.class("app-main").children(
        Topbar(h, { onMenu: M.OpenedMenu(), crumbs }),
        (route.name === "scouting" || list !== null) &&
          h.main.key("scouting").class(`${hidden(onTable)} fill${stale ? " stale" : ""}`)
            .children(
              h.lazy(
                scoutingScreen,
                list,
                model.total,
                model.catalog as Catalog | null,
                model.ratings as ReadonlyArray<ApiRatingInfo>,
                model.rating,
                model.championNames as ChampionNames,
                model.category,
                model.filters,
                model.query,
                model.period,
                model.sort,
                model.dir,
                model.loadingMore,
                watch
              )
            ),
        body !== false &&
          h.main.key(`screen ${other}`).class(`${hidden(!onTable)}${otherRoute.name === "watch" ? " fill" : ""}`)
            .children(body),
        h.footer.class("app-legal").children(t("legal.riot"))
      ),
      (() => {
        const paletteModule = loadedScreen("palette")
        return palette !== "" && paletteModule !== undefined && paletteModule.CommandPalette(h, {
          open: true,
          items: palette === "champion"
            ? championItems(model.champions as ReadonlyArray<ApiChampionRef>, championFilter(model.filters) !== "")
            : [...(palette === "go" ? SCREEN_ITEMS() : []), ...playerItems(directory)],
          placeholder: palette === "champion"
            ? t("scouting.champion.placeholder")
            : palette === "go"
            ? t("palette.placeholder")
            : t("compare.pick"),
          onPick: (id) => M.PickedCommand({ id }),
          onClose: M.ClosedPalette()
        })
      })(),
      Toasts(
        h,
        model.toast === null ? [] : [{
          ...(model.toast as { key: string; text: string; tone: "ok" | "error" }),
          onClose: M.ClosedToast({ key: (model.toast as { key: string }).key })
        }]
      )
    )
  }
})

export const App = AppBase.pipe(
  Component.provide(
    Layer.mergeAll(
      Go.layer,
      LoadCatalog.layer,
      LoadRatings.layer,
      LoadScreen.layer,
      LoadChampionNames.layer,
      LoadChampions.layer,
      ReplaceUrl.layer,
      LoadDirectory.layer,
      LoadList.layer,
      LoadDetail.layer,
      LoadContext.layer,
      Prefetch.layer,
      LoadWatch.layer,
      SaveWatch.layer,
      ReadWatch.layer,
      ExportWatch.layer,
      ImportWatch.layer,
      DismissToast.layer
    )
  )
)
export type { AppMsg }
