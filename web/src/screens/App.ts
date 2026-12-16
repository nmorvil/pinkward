// The application's shell: the sidebar, the top bar, the command palette, the route (Effect UI's Router, `routes.ts`)
// and what the screens share (the period, the catalogs, the watchlist). Each screen is a component that owns its own
// state and loads: `scouting.ts`, `player.ts`, `compare.ts`, `watch.ts`, and the pages of `pages.ts`.
import { Command, Component, Head, Mount, Router, Subscription, UiSchema, View } from "@effect/ui"
import { Html, HtmlSubscription } from "@effect/ui/html"
import { Effect, Layer, Option, Schema, Stream } from "effect"
import {
  type ApiChampionRef,
  ApiPlayer,
  ApiRatingInfo,
  Catalog,
  catalog,
  type ChampionNames,
  championNames,
  championRefs,
  championsPlayed,
  EMPTY_CHAMPION_NAMES,
  player,
  playerContext,
  players,
  prefetchPlayer,
  ratingCatalog,
  swr,
  userWaiting,
  viaApi
} from "../data/api.ts"
import { API_ROLE, defaultRating, splitId, toRole } from "../data/derive.ts"
import { ApiError, errorText } from "../data/errors.ts"
import {
  exportText,
  importText,
  markSeen,
  observe,
  startVisit,
  toggle,
  type Watchlist,
  WatchStore
} from "../data/watch.ts"
import { num, t } from "../i18n/index.ts"
import { SOURCE_URL } from "../project.ts"
import { pointerOnRow } from "../ui/DataTable.ts"
import {
  type CommandItem,
  ErrorState,
  Icon,
  ROLES,
  Sidebar,
  type SidebarItem,
  type SidebarSection,
  Skeleton,
  Toasts,
  Topbar
} from "../ui/index.ts"
import { typed } from "../ui/typed.ts"
import { pageAt, pageComponent, PAGES } from "./pages.ts"
import {
  AppRoute,
  compareRoute,
  DEFAULT_PERIOD,
  href,
  isSheet,
  namesTable,
  periodOf,
  playerRoute,
  SCOUTING,
  type Search,
  WATCH
} from "./routes.ts"
import { ScoutingPage } from "./scouting.ts"
import "./App.css"
import "../ui/CommandPalette.css"

// The screens other than the table load on first use; hovering a row loads the sheet's ahead (`Prefetch`).
const PlayerSheet = Component.lazy("PlayerSheet", () => import("./player.ts").then((m) => m.PlayerSheet))
const ComparePage = Component.lazy("Compare", () => import("./compare.ts").then((m) => m.ComparePage))
const WatchPage = Component.lazy("Watchlist", () => import("./watch.ts").then((m) => m.WatchPage))
const CommandPalette = Component.lazy(
  "CommandPalette",
  () => import("../ui/CommandPalette.ts").then((m) => m.CommandPaletteComponent)
)

/** What a lazy screen shows while its code loads, when nothing should. */
const NOTHING = View.text("")

const Msg = UiSchema.TaggedEnum({
  ChangedRoute: { route: AppRoute },
  LoadedCatalog: { catalog: Catalog },
  LoadedRatings: { ratings: Schema.Array(ApiRatingInfo) },
  LoadedChampionNames: { names: typed<ChampionNames>() },
  LoadedDirectory: { players: Schema.Array(ApiPlayer) },
  LoadedChampions: { champions: typed<ReadonlyArray<ApiChampionRef>>() },
  Failed: { error: ApiError },
  Retried: {},
  OpenedPlayer: { id: Schema.String },
  HoveredRow: { id: Schema.String },
  Prerender: { puuid: Schema.String, period: Schema.String },
  PickedPeriod: { value: Schema.String },
  Named: { puuid: Schema.String, riotId: Schema.String },
  TouchedSheet: {},
  OpenedPalette: { mode: Schema.String },
  ClosedPalette: {},
  PickedCommand: { id: Schema.String },
  OpenedMenu: {},
  ClosedMenu: {},
  ToggledWatch: { puuid: Schema.String, riotId: Schema.String },
  ObservedWatch: { players: Schema.Array(ApiPlayer) },
  LoadedWatchlist: { list: typed<Watchlist>() },
  FocusedWindow: {},
  MarkedSeen: {},
  ExportedWatch: {},
  PickedImport: { file: Schema.instanceOf(File) },
  ImportedWatch: { text: Schema.String },
  FailedImport: {},
  ClosedToast: { key: Schema.String }
})

// ---- Commands ------------------------------------------------------------------------------------

class LoadCatalog extends Command.Service<LoadCatalog>()("pinkward/LoadCatalog", {
  args: {},
  success: Msg,
  stream: true,
  mode: "switch"
}) {
  static readonly layer = this.toLayer(
    viaApi.stream(() => swr(catalog, (c) => Msg.LoadedCatalog({ catalog: c }), (error) => Msg.Failed({ error })))
  )
}

class LoadRatings extends Command.Service<LoadRatings>()("pinkward/LoadRatings", { args: {}, success: Msg }) {
  static readonly layer = this.toLayer(
    viaApi.effect(() => Effect.map(ratingCatalog, (ratings) => Msg.LoadedRatings({ ratings })))
  )
}

/** The champions' display names, loaded once at startup in the background; screens fall back to Riot's names. */
class LoadChampionNames extends Command.Service<LoadChampionNames>()("pinkward/LoadChampionNames", {
  args: {},
  success: Msg
}) {
  static readonly layer = this.toLayer(
    viaApi.effect(() => Effect.map(championNames, (names) => Msg.LoadedChampionNames({ names })))
  )
}

/** The pause before a hovered row is loaded: the pointer passing over rows asks nothing. */
const HOVER_DELAY = "80 millis"
/** The rest on a row, from the pointer's arrival, after which its sheet is drawn ahead (hidden) once loaded. */
const PRERENDER_AFTER = 250

/** The browser's next idle moment (at most `timeout` ms away). */
const idle = (timeout: number) =>
  Effect.callback<void>((resume) => {
    const done = () => resume(Effect.void)
    if (typeof requestIdleCallback !== "function") {
      const id = setTimeout(done, 0)
      return Effect.sync(() => clearTimeout(id))
    }
    const id = requestIdleCallback(done, { timeout })
    return Effect.sync(() => cancelIdleCallback(id))
  })

/**
 * Loads the sheet of the hovered row (its code and its data) ahead of the click; hovering another row cuts it. Then,
 * while the pointer still rests on the row and the browser is idle, asks for the sheet to be drawn ahead
 * (`Prerender`): drawing it is the longest part of opening it. Never while a request of the user is on its way.
 */
class Prefetch extends Command.Service<Prefetch>()("pinkward/Prefetch", {
  args: { puuid: Schema.String, period: Schema.String },
  success: Schema.Union([Msg, Component.Noop]),
  mode: "switch"
}) {
  static readonly layer = this.toLayer(
    viaApi.effect(({ period, puuid }: { puuid: string; period: string }) =>
      Effect.gen(function*() {
        const start = performance.now()
        yield* Effect.sleep(HOVER_DELAY)
        void PlayerSheet.preload()
        if (!(yield* prefetchPlayer(puuid, period))) return Component.noop
        const wait = PRERENDER_AFTER - (performance.now() - start)
        if (wait > 0) yield* Effect.sleep(wait)
        yield* idle(300)
        return pointerOnRow() && !userWaiting() ? Msg.Prerender({ puuid, period }) : Component.noop
      })
    )
  )
}

const LAZY = { palette: CommandPalette, compare: ComparePage } as const

/** Loads a screen's code ahead (the comparison, while its player is being picked). */
class Preload extends Command.Service<Preload>()("pinkward/Preload", {
  args: { screen: Schema.Literals(["palette", "compare"]) },
  success: Component.Noop
}) {
  static readonly layer = this.toLayer(({ screen }) =>
    Effect.promise(() => LAZY[screen].preload()).pipe(Effect.as(Component.noop))
  )
}

/** A command handler that reads or writes the watchlist through the `WatchStore` of its layer. */
const viaStore = <A, M>(f: (store: WatchStore["Service"], args: A) => Effect.Effect<M>) =>
  WatchStore.use((s) => Effect.succeed((args: A) => f(s, args)))

class SaveWatch extends Command.Service<SaveWatch>()("pinkward/SaveWatch", {
  args: { list: typed<Watchlist>() },
  success: Component.Noop
}) {
  static readonly layer = this.toLayer(
    viaStore((s, { list }: { list: Watchlist }) => Effect.as(s.write(list), Component.noop))
  )
}

/** The list as another tab may have left it: read again when the window comes back. */
class ReadWatch extends Command.Service<ReadWatch>()("pinkward/ReadWatch", { args: {}, success: Msg }) {
  static readonly layer = this.toLayer(viaStore((s) => Effect.map(s.read, (list) => Msg.LoadedWatchlist({ list }))))
}

class ExportWatch extends Command.Service<ExportWatch>()("pinkward/ExportWatch", {
  args: { text: Schema.String, filename: Schema.String },
  success: Component.Noop
}) {
  static readonly layer = this.toLayer(({ filename, text }) =>
    Effect.sync(() => {
      const url = URL.createObjectURL(new Blob([text], { type: "application/json" }))
      const a = document.createElement("a")
      a.href = url
      a.download = filename
      a.click()
      setTimeout(() => URL.revokeObjectURL(url), 1000)
      return Component.noop
    })
  )
}

class ImportWatch extends Command.Service<ImportWatch>()("pinkward/ImportWatch", {
  args: { file: Schema.instanceOf(File) },
  success: Msg
}) {
  static readonly layer = this.toLayer(({ file }) =>
    Effect.tryPromise(() => file.text()).pipe(
      Effect.map((text) => Msg.ImportedWatch({ text })),
      Effect.catch(() => Effect.succeed(Msg.FailedImport()))
    )
  )
}

/** How long a message stays at the bottom of the screen. */
const TOAST_FOR = "5 seconds"

class DismissToast extends Command.Service<DismissToast>()("pinkward/DismissToast", {
  args: { key: Schema.String },
  success: Msg
}) {
  static readonly layer = this.toLayer(({ key }) =>
    Effect.sleep(TOAST_FOR).pipe(Effect.map(() => Msg.ClosedToast({ key })))
  )
}

// A parked screen (see the view) must not keep or take the focus, nor be read: `inert`, and the focus left in it (the
// row clicked) goes. Both make the browser compute styles and layout at once: done once the switch is on screen, not
// in the frame that shows it. The screen shown takes the focus once it is settled, so a route change does not leave
// focus on the body or the parked element.
const Parked = Mount.make(
  "Parked",
  { args: { parked: Schema.Boolean } },
  (node: HTMLElement, args, changes) => {
    const settle = (parked: boolean) =>
      Effect.callback<void>((resume) => {
        let timer: ReturnType<typeof setTimeout> | undefined
        let frame = requestAnimationFrame(() => {
          // The change may reach the mount before the frame that draws it: one frame more, then after it.
          frame = requestAnimationFrame(() => {
            timer = setTimeout(() => {
              const focused = document.activeElement
              if (parked && focused instanceof HTMLElement && node.contains(focused)) focused.blur()
              if (node.hasAttribute("inert") !== parked) node.toggleAttribute("inert", parked)
              if (!parked) node.focus({ preventScroll: true })
              resume(Effect.void)
            })
          })
        })
        return Effect.sync(() => {
          cancelAnimationFrame(frame)
          if (timer !== undefined) clearTimeout(timer)
        })
      })
    return Effect.andThen(settle(args.parked), Stream.runForEach(changes, ({ parked }) => settle(parked))).pipe(
      Effect.as(Component.noop)
    )
  }
)

// ---- The model -----------------------------------------------------------------------------------

const Sheet = Schema.Struct({
  route: AppRoute,
  /** Counts the sheets opened: a sheet opened again after it was touched is a new one (it starts afresh). */
  gen: Schema.Number,
  dirty: Schema.Boolean
})

const Toast = Schema.Struct({ key: Schema.String, text: Schema.String, tone: Schema.Literals(["ok", "error"]) })

const Model = Schema.Struct({
  route: AppRoute,
  /** The search of the last scouting address: a bare `#/` goes back to it. */
  scoutingSearch: typed<Search>(),
  /** The table has been shown: it stays drawn (parked) behind the other screens. */
  scoutingSeen: Schema.Boolean,
  /** The last sheet or comparison shown: it stays drawn, hidden, while the table shows (see the view). */
  sheet: Schema.NullOr(Sheet),
  period: Schema.String,
  catalog: Schema.NullOr(Catalog),
  /** Null until the API answers (the table's default sort waits for them). */
  ratings: Schema.NullOr(Schema.Array(ApiRatingInfo)),
  championNames: typed<ChampionNames>(),
  /** The most played players: the palette's list and the duo links (not the scouting table). */
  directory: Schema.NullOr(Schema.Array(ApiPlayer)),
  /** The champions of the picker, for the table's period and role filter. */
  champions: typed<ReadonlyArray<ApiChampionRef>>(),
  /** The Riot IDs the sheets told (the breadcrumb). */
  names: Schema.Record(Schema.String, Schema.String),
  failure: Schema.NullOr(ApiError),
  attempt: Schema.Number,
  palette: Schema.String,
  menu: Schema.Boolean,
  /** The watchlist (`../data/watch.ts`), as kept in this browser, and the rows the watchlist screen showed last. */
  watch: typed<Watchlist>(),
  watchRows: Schema.NullOr(Schema.Array(ApiPlayer)),
  /** The message at the bottom of the screen: `{ key, text, tone }`, or null. */
  toast: Schema.NullOr(Toast),
  toastSeq: Schema.Number
})
type Model = typeof Model.Type

const onScouting = (route: AppRoute) => route._tag === "Scouting" || route._tag === "NotFound"
const searchOfRoute = (route: AppRoute): Search => route._tag === "Scouting" ? route.search : {}

const routeTitle = (route: AppRoute): string => {
  switch (route._tag) {
    case "Scouting":
    case "NotFound":
      return t("app.scouting")
    case "Player":
      return t("app.player")
    case "Compare":
      return t("app.compare")
    case "Watch":
      return t("watch.title")
    case "Page":
      return pageAt(route.params.path)?.label() ?? t("app.scouting")
  }
}

/** The scouting address with these filters and this period. */
const scoutingWith = (search: Search, period: string) =>
  AppRoute.Scouting({ search: { ...search, period: period === DEFAULT_PERIOD ? undefined : period } })

const replace = (route: AppRoute) => Router.replace(AppRoute, route).pipe(Command.asNoop)
const push = (route: AppRoute) => Router.push(AppRoute, route).pipe(Command.asNoop)

const sameRoute = (a: AppRoute | undefined, b: AppRoute) => a !== undefined && href(a) === href(b)

/** The sheet for a sheet route: the one kept when it is the same and untouched, else a fresh one. */
const sheetFor = (m: Model, route: AppRoute): Model["sheet"] =>
  m.sheet !== null && sameRoute(m.sheet.route, route) && !m.sheet.dirty
    ? m.sheet
    : { route, gen: (m.sheet?.gen ?? 0) + 1, dirty: false }

/** The rating the watchlist compares: the table's, else the default one. */
const watchRating = (m: Model) => {
  const ratings = m.ratings ?? []
  const asked = m.scoutingSearch.rating
  return ratings.some((r) => r.rating === asked) ? asked! : defaultRating(ratings) ?? ""
}

/** The list with what the watchlist screen showed as last seen (the next visit measures from it). A rating is part
 * of what is seen: only once the ratings are known. */
const observed = (m: Model, rows: ReadonlyArray<ApiPlayer> | null): Model =>
  rows === null || m.ratings === null
    ? m
    : { ...m, watch: observe(m.watch, rows, watchRating(m), Date.now()) }

const toast = (m: Model, text: string, tone: "ok" | "error") => {
  const key = `t${m.toastSeq + 1}`
  return { model: { ...m, toast: { key, text, tone }, toastSeq: m.toastSeq + 1 }, dismiss: DismissToast.make({ key }) }
}

/** The palette's screens: `go:<address>`. */
const SCREEN_ITEMS = (): ReadonlyArray<CommandItem> => [
  { id: `go:${href(SCOUTING)}`, group: t("app.screens"), label: t("app.scouting"), icon: "users" },
  { id: `go:${href(WATCH)}`, group: t("app.screens"), label: t("app.watch"), icon: "star" },
  ...PAGES.map((p): CommandItem => ({
    id: `go:${href(AppRoute.Page({ params: { path: p.path } }))}`,
    group: t("app.screens"),
    label: p.label(),
    icon: p.icon
  }))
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

/** The sidebar entries of the pages of a section. */
const pageItems = (section: "main" | "library", route: AppRoute): ReadonlyArray<SidebarItem> =>
  PAGES.filter((p) => p.section === section).map((p) => ({
    key: p.path,
    label: p.label(),
    icon: p.icon,
    href: href(AppRoute.Page({ params: { path: p.path } })),
    active: route._tag === "Page" && route.params.path === p.path
  }))

// ---- The component -------------------------------------------------------------------------------

/** Riot's legal notice and the link to the source (the AGPL's offer): at the foot of the sidebar, which a phone opens
 * from the menu, and at the end of the pages that scroll. The scouting table and the watchlist fill the screen. */
const Legal = <M>(h: Html.H<M>) =>
  h.footer.class("app-legal").children(
    h.a.class("app-source").attr("href", SOURCE_URL).attr("target", "_blank").attr("rel", "noopener").children(
      Icon(h, "code", { size: 14 }),
      t("app.source")
    ),
    h.p.children(t("legal.riot"))
  )

const AppBase = Html.component({
  name: "App",
  props: Schema.Struct({ route: AppRoute, watch: typed<Watchlist>() }),
  model: Model,
  message: Msg,
  // The route comes back from the address; the rest is reloaded, or the cache's.
  restore: false
}).make({
  init: ($) => {
    const route = $.props.route
    const kept = $.props.watch
    const watch = startVisit(kept, Date.now())
    const search = searchOfRoute(route)
    const model: Model = {
      route,
      scoutingSearch: search,
      scoutingSeen: onScouting(route),
      sheet: isSheet(route) ? { route, gen: 1, dirty: false } : null,
      period: namesTable(search) ? periodOf(search) : DEFAULT_PERIOD,
      catalog: null,
      ratings: null,
      championNames: EMPTY_CHAMPION_NAMES,
      directory: null,
      champions: [],
      names: {},
      failure: null,
      attempt: 0,
      palette: "",
      menu: false,
      watch,
      watchRows: null,
      toast: null,
      toastSeq: 0
    }
    return $.set(model).run(
      ...(watch === kept ? [] : [SaveWatch.make({ list: watch })]),
      LoadCatalog.make({}),
      LoadRatings.make({}),
      LoadChampionNames.make({})
    )
  },
  update: ($, msg) => {
    const m = $.model
    switch (msg._tag) {
      case "ChangedRoute": {
        const route = msg.route
        const base: Model = { ...m, route, menu: false, palette: "", scoutingSeen: m.scoutingSeen || onScouting(route) }
        if (route._tag === "Scouting" && namesTable(route.search)) {
          const period = periodOf(route.search)
          // The sheet kept behind the table was for the other period: dropped rather than drawn again, hidden.
          return $.set({
            ...base,
            scoutingSearch: route.search,
            period,
            ...(period === m.period ? {} : { sheet: null })
          })
        }
        if (onScouting(route)) {
          // A bare `#/` (a link, the sidebar) goes back to the table as it was left, in the period on now.
          const back = scoutingWith(m.scoutingSearch, m.period)
          return namesTable(back.search) ? $.set(base).run(replace(back)) : $.set(base)
        }
        return $.set(isSheet(route) ? { ...base, sheet: sheetFor(m, route) } : base)
      }
      case "LoadedCatalog":
        return m.catalog === msg.catalog ? m : $.set({ ...m, catalog: msg.catalog })
      case "LoadedRatings": {
        const next = observed({ ...m, ratings: msg.ratings }, m.watchRows)
        return $.set(next).run(...(next.watch === m.watch ? [] : [SaveWatch.make({ list: next.watch })]))
      }
      case "LoadedChampionNames":
        return m.championNames === msg.names ? m : $.set({ ...m, championNames: msg.names })
      case "LoadedDirectory":
        return m.directory === msg.players ? m : $.set({ ...m, directory: msg.players })
      case "LoadedChampions":
        return m.champions === msg.champions ? m : $.set({ ...m, champions: msg.champions })
      case "Failed":
        return $.set({ ...m, failure: msg.error })
      case "Retried":
        return $.set({ ...m, failure: null, attempt: m.attempt + 1 }).run(LoadCatalog.make({}))
      case "OpenedPlayer":
        return $.run(push(playerRoute(msg.id)))
      case "HoveredRow":
        // What is already in the cache is not asked again (`prefetchPlayer`): the sheet is still drawn ahead.
        return sameRoute(m.sheet?.route, playerRoute(msg.id))
          ? m
          : $.run(Prefetch.make({ puuid: msg.id, period: m.period }))
      case "Prerender": {
        // The sheet of the row the pointer rests on, its data kept: drawn now, hidden, so that the click only shows it.
        const route = playerRoute(msg.puuid)
        if (
          !onScouting(m.route) || msg.period !== m.period || sameRoute(m.sheet?.route, route) || m.palette !== "" ||
          m.menu || m.failure !== null ||
          player(msg.puuid, { period: msg.period, role: "", champion: "" }).peek() === undefined ||
          playerContext(msg.puuid, msg.period).peek() === undefined
        ) return m
        return $.set({ ...m, sheet: { route, gen: (m.sheet?.gen ?? 0) + 1, dirty: false } })
      }
      case "PickedPeriod":
        // On the table, the period is in its address; elsewhere (a sheet) it is the application's.
        return onScouting(m.route)
          ? $.run(replace(scoutingWith(m.scoutingSearch, msg.value)))
          : $.set({ ...m, period: msg.value })
      case "Named":
        return m.names[msg.puuid] === msg.riotId ? m : $.set({ ...m, names: { ...m.names, [msg.puuid]: msg.riotId } })
      case "TouchedSheet":
        return m.sheet === null || m.sheet.dirty ? m : $.set({ ...m, sheet: { ...m.sheet, dirty: true } })
      case "OpenedPalette":
        return $.set({ ...m, palette: msg.mode, menu: false }).run(
          Preload.make({ screen: "palette" }),
          ...(msg.mode === "vs" || msg.mode === "a" || msg.mode === "b" ? [Preload.make({ screen: "compare" })] : [])
        )
      case "ClosedPalette":
        return $.set({ ...m, palette: "" })
      case "PickedCommand": {
        const route = m.route
        const id = msg.id
        if (m.palette === "champion") {
          // "champion:<alias>" sets the table's champion filter, "champion:" removes it: through its address.
          const alias = id.slice("champion:".length)
          const search = { ...m.scoutingSearch, champion: alias === "" ? undefined : alias }
          return $.set({ ...m, palette: "" }).run(replace(scoutingWith(search, m.period)))
        }
        const picked = id.startsWith("player:") ? id.slice("player:".length) : ""
        const target = id.startsWith("go:")
          ? Option.getOrElse(AppRoute.parse(id.slice("go:".length)), () => SCOUTING)
          : m.palette === "vs" && route._tag === "Player"
          ? compareRoute(route.params.id, picked)
          : m.palette === "a" && route._tag === "Compare"
          ? compareRoute(picked, route.params.b)
          : m.palette === "b" && route._tag === "Compare"
          ? compareRoute(route.params.a, picked)
          : playerRoute(picked)
        return $.set({ ...m, palette: "" }).run(push(target))
      }
      case "OpenedMenu":
        return $.set({ ...m, menu: true })
      case "ClosedMenu":
        return $.set({ ...m, menu: false })
      case "ToggledWatch": {
        const watch = toggle(m.watch, msg.puuid, msg.riotId, Date.now())
        return $.set({ ...m, watch }).run(SaveWatch.make({ list: watch }))
      }
      case "ObservedWatch": {
        const rows = msg.players
        const next = observed({ ...m, watchRows: rows }, rows)
        return $.set(next).run(...(next.watch === m.watch ? [] : [SaveWatch.make({ list: next.watch })]))
      }
      // Another tab may have changed the list: the window coming back reads it again.
      case "FocusedWindow":
        return $.run(ReadWatch.make({}))
      case "LoadedWatchlist":
        // Read from the storage: nothing to write back.
        return JSON.stringify(msg.list) === JSON.stringify(m.watch) ? m : $.set({ ...m, watch: msg.list })
      case "MarkedSeen": {
        const watch = markSeen(m.watch)
        return $.set({ ...m, watch }).run(SaveWatch.make({ list: watch }))
      }
      case "ExportedWatch":
        return $.run(ExportWatch.make({ text: exportText(m.watch), filename: "pinkward-watchlist.json" }))
      case "PickedImport":
        return $.run(ImportWatch.make({ file: msg.file }))
      case "ImportedWatch": {
        const result = importText(m.watch, msg.text)
        if (result === undefined) {
          const tt = toast(m, t("watch.importFailed"), "error")
          return $.set(tt.model).run(tt.dismiss)
        }
        const text = result.dropped === 0
          ? t("watch.imported", { n: num(result.added) })
          : t("watch.importedDropped", { n: num(result.added), dropped: num(result.dropped) })
        const tt = toast({ ...m, watch: result.list }, text, "ok")
        return $.set(tt.model).run(SaveWatch.make({ list: result.list }), tt.dismiss)
      }
      case "FailedImport": {
        const tt = toast(m, t("watch.importFailed"), "error")
        return $.set(tt.model).run(tt.dismiss)
      }
      case "ClosedToast":
        return m.toast?.key === msg.key ? $.set({ ...m, toast: null }) : m
    }
  },
  subscriptions: ({ model }) => {
    const search = model.scoutingSearch
    const role = (API_ROLE as Readonly<Record<string, string>>)[(search.role ?? "").toUpperCase()] ?? ""
    return [
      Router.subscription(AppRoute, model.route, (route) => Msg.ChangedRoute({ route })),
      HtmlSubscription.onDocument(
        "keydown",
        ({ ctrl, key, meta }) =>
          (ctrl || meta) && key.toLowerCase() === "k" ? Msg.OpenedPalette({ mode: "go" }) : undefined,
        { preventDefault: true }
      ),
      HtmlSubscription.onWindow("focus", () => Msg.FocusedWindow()),
      // The players the palette and the duo links know: the most played, whatever the scouting filters.
      Subscription.make("directory", [model.period, model.attempt], () =>
        swr(
          players({
            period: model.period,
            role: "",
            q: "",
            tracked: false,
            champion: "",
            tier: "",
            lp_min: "",
            lp_max: "",
            sort: "games",
            dir: "desc",
            limit: 200,
            offset: 0
          }),
          (page) => Msg.LoadedDirectory({ players: page.players }),
          (error) => Msg.Failed({ error })
        )),
      // The champions of the picker: those played in the table's period and role, named by Community Dragon.
      // Without the list, the picker is just empty.
      Subscription.make("champions", [model.period, role], () =>
        Stream.unwrap(Effect.map(championNames, (names) =>
          swr(
            championsPlayed(model.period, role),
            (played) => Msg.LoadedChampions({ champions: championRefs(played, names) }),
            () => Msg.LoadedChampions({ champions: [] })
          ))))
    ]
  },
  head: ({ model }) => [Head.title(`${routeTitle(model.route)} · Pinkward`)],
  view: (h, model) => {
    const route = model.route
    if (route._tag === "Page" && pageAt(route.params.path)?.bare === true) {
      const page = pageAt(route.params.path)!
      return h.div.class("kit-shell").children(
        pageComponent(page)(h, { key: page.path, fallback: () => NOTHING }),
        Legal(h)
      )
    }
    const catalogOf = model.catalog
    const ratings = model.ratings
    const names = model.championNames
    const directory = model.directory ?? []
    const watch = model.watch
    const search = model.scoutingSearch
    const nameOf = (id: string) => {
      const known = model.names[id] ?? player(id, { period: model.period, role: "", champion: "" }).peek()?.riot_id
      return known === undefined ? "…" : splitId(known).name
    }
    const scouting = onScouting(route)
    const sections = ([
      {
        items: [
          {
            key: "scouting",
            label: t("app.scouting"),
            icon: "users",
            href: href(SCOUTING),
            active: route._tag !== "Watch" && route._tag !== "Page"
          },
          {
            key: "watch",
            label: t("app.watch"),
            icon: "star",
            href: href(WATCH),
            active: route._tag === "Watch",
            ...(watch.length === 0 ? {} : { count: watch.length })
          },
          ...pageItems("main", route)
        ]
      },
      { label: t("app.library"), items: pageItems("library", route) }
    ] satisfies ReadonlyArray<SidebarSection>).filter((s) => s.items.length > 0)
    const crumbs = scouting
      ? [{ label: t("app.scouting") }]
      : route._tag === "Watch"
      ? [{ label: t("app.watch") }]
      : route._tag === "Page"
      ? [{ label: pageAt(route.params.path)?.label() ?? "" }]
      : route._tag === "Player"
      ? [{ label: t("app.scouting"), href: href(SCOUTING) }, { label: nameOf(route.params.id) }]
      : [{ label: t("app.scouting"), href: href(SCOUTING) }, {
        label: t("compare.title", { a: nameOf(route.params.a), b: nameOf(route.params.b) })
      }]
    const failed = model.failure !== null
    const onTable = scouting && !failed
    // The other screen: the route's, else the last sheet left. Each screen keeps its own scroll area, both in the same
    // place (`App.css`): the one not shown is hidden, not removed, so going back and forth only shows it again, without
    // building or even laying it out again. A parked screen whose props do not change is not rendered again.
    const other = failed ? undefined : scouting ? model.sheet?.route : route
    const gen = model.sheet?.gen ?? 0
    const active = !onTable
    const skeleton = (className: string) => () =>
      h.div.class(`app-page ${className}`).children(Skeleton(h, { lines: 6 }))
    const body = failed
      ? h.div.class("app-page error").children(
        ErrorState(h, { message: errorText(model.failure!), onRetry: Msg.Retried() })
      )
      : other === undefined
      ? false
      : other._tag === "Player"
      ? PlayerSheet(h, {
        key: `${other.params.id}:${gen}`,
        props: {
          id: other.params.id,
          period: model.period,
          active,
          catalog: catalogOf,
          ratings: ratings ?? [],
          championNames: names,
          directory,
          watched: watch.some((w) => w.puuid === other.params.id)
        },
        onEmit: {
          PickedPeriod: ({ value }) => Msg.PickedPeriod({ value }),
          ToggledWatch: ({ puuid, riotId }) => Msg.ToggledWatch({ puuid, riotId }),
          OpenedCompare: () => Msg.OpenedPalette({ mode: "vs" }),
          Named: ({ puuid, riotId }) => Msg.Named({ puuid, riotId }),
          Touched: () => Msg.TouchedSheet()
        },
        fallback: skeleton("player")
      })
      : other._tag === "Compare"
      ? ComparePage(h, {
        key: `${other.params.a}/${other.params.b}:${gen}`,
        props: {
          a: other.params.a,
          b: other.params.b,
          period: model.period,
          active,
          catalog: catalogOf,
          ratings: ratings ?? [],
          championNames: names
        },
        onEmit: {
          ChangedSide: ({ side }) => Msg.OpenedPalette({ mode: side }),
          Named: ({ puuid, riotId }) => Msg.Named({ puuid, riotId }),
          Touched: () => Msg.TouchedSheet()
        },
        fallback: skeleton("compare")
      })
      : other._tag === "Watch"
      ? WatchPage(h, {
        key: "watch",
        props: { list: watch, catalog: catalogOf, rating: watchRating(model), active },
        onEmit: {
          Opened: ({ id }) => Msg.OpenedPlayer({ id }),
          Hovered: ({ id }) => Msg.HoveredRow({ id }),
          ToggledWatch: ({ puuid, riotId }) => Msg.ToggledWatch({ puuid, riotId }),
          MarkedSeen: () => Msg.MarkedSeen(),
          Exported: () => Msg.ExportedWatch(),
          PickedImport: ({ file }) => Msg.PickedImport({ file }),
          Observed: ({ players }) => Msg.ObservedWatch({ players })
        },
        fallback: skeleton("watch fill")
      })
      : other._tag === "Page"
      ? h.div.class("app-page").children(
        pageComponent(pageAt(other.params.path)!)(h, {
          key: other.params.path,
          fallback: () => Skeleton(h, { lines: 6 })
        })
      )
      : false
    const hidden = (shown: boolean) => shown ? "app-body" : "app-body parked"
    const palette = model.palette
    const otherKey = failed ? "error" : other === undefined ? "" : href(other)
    return h.div.class("app").children(
      Sidebar(h, { brand: "Pinkward", sections, open: model.menu, onClose: Msg.ClosedMenu(), footer: [Legal(h)] }),
      h.div.class("app-main").children(
        Topbar(h, { onMenu: Msg.OpenedMenu(), crumbs }),
        model.scoutingSeen &&
          h.main.key("scouting").class(`${hidden(onTable)} fill`).attr("tabindex", "-1")
            .onMount(Parked({ parked: !onTable })).children(
              ScoutingPage(h, {
                key: "scouting",
                props: {
                  search,
                  period: model.period,
                  active: onTable,
                  catalog: catalogOf,
                  ratings,
                  championNames: names,
                  watch
                },
                onEmit: {
                  Opened: ({ id }) => Msg.OpenedPlayer({ id }),
                  Hovered: ({ id }) => Msg.HoveredRow({ id }),
                  OpenedChampions: () => Msg.OpenedPalette({ mode: "champion" }),
                  ToggledWatch: ({ puuid, riotId }) => Msg.ToggledWatch({ puuid, riotId })
                }
              })
            ),
        body !== false &&
          h.main.key(`screen ${otherKey}`).class(`${hidden(!onTable)}${other?._tag === "Watch" ? " fill" : ""}`)
            .attr("tabindex", "-1").onMount(Parked({ parked: onTable }))
            .children(body, other?._tag !== "Watch" && Legal(h))
      ),
      palette !== "" && CommandPalette(h, {
        key: "palette",
        props: {
          open: true,
          items: palette === "champion"
            ? championItems(model.champions, (search.champion ?? "") !== "")
            : [...(palette === "go" ? SCREEN_ITEMS() : []), ...playerItems(directory)],
          placeholder: palette === "champion"
            ? t("scouting.champion.placeholder")
            : palette === "go"
            ? t("palette.placeholder")
            : t("compare.pick")
        },
        onEmit: { Picked: ({ id }) => Msg.PickedCommand({ id }), RequestedClose: () => Msg.ClosedPalette() },
        fallback: () => NOTHING
      }),
      Toasts(
        h,
        model.toast === null ? [] : [{
          ...model.toast,
          onClose: Msg.ClosedToast({ key: model.toast.key })
        }]
      )
    )
  }
})

export const App = AppBase.pipe(
  Component.provide(
    Layer.mergeAll(
      LoadCatalog.layer,
      LoadRatings.layer,
      LoadChampionNames.layer,
      Prefetch.layer,
      Preload.layer,
      SaveWatch.layer,
      ReadWatch.layer,
      ExportWatch.layer,
      ImportWatch.layer,
      DismissToast.layer
    )
  )
)

/** The application's initial props: the address's route, and the watchlist kept in this browser. */
export const appProps = Effect.all({
  route: Router.currentRoute(AppRoute),
  watch: WatchStore.use((s) => s.read)
})
