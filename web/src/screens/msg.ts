// The messages of the application, its commands (load data, change the address) and the route parser.
import { Command, UiSchema } from "@effect/ui"
import { Effect, Schema, Stream } from "effect"
import {
  catalog,
  championNames,
  championRefs,
  championsPlayed,
  player,
  playerContext,
  players,
  type PlayersQuery,
  prefetchPlayer,
  ratingCatalog,
  type Resource,
  swr,
  userWaiting,
  viaApi
} from "../data/api.ts"
import { ApiError, NetworkError } from "../data/errors.ts"
import { readWatchlist, type Watchlist, writeWatchlist } from "../data/watch.ts"
import { pointerOnRow } from "../ui/DataTable.ts"
import { loadScreen, type ScreenName } from "./lazy.ts"
import { pageAt } from "./pages.ts"

export const Msg = UiSchema.TaggedEnum({
  Navigated: { hash: Schema.String },
  LoadedCatalog: { catalog: Schema.Any },
  LoadedDirectory: { players: Schema.Any },
  LoadedList: {
    seq: Schema.Number,
    key: Schema.String,
    players: Schema.Any,
    total: Schema.Number,
    offset: Schema.Number
  },
  LoadedDetail: { key: Schema.String, puuid: Schema.String, detail: Schema.Any },
  LoadedRatings: { ratings: Schema.Any },
  LoadedChampions: { champions: Schema.Any },
  LoadedChampionNames: { names: Schema.Any },
  LoadedContext: { key: Schema.String, context: Schema.Any },
  LoadedScreen: { screen: Schema.String },
  FailedLoad: { error: ApiError },
  Retried: {},
  Typed: { value: Schema.String },
  PickedCategory: { value: Schema.String },
  PickedPeriod: { value: Schema.String },
  PickedRating: { value: Schema.String },
  AddedFilter: { value: Schema.String },
  RemovedFilter: { key: Schema.String },
  ClearedFilters: {},
  SortedBy: { key: Schema.String, desc: Schema.Boolean },
  LoadMore: {},
  OpenedRow: { id: Schema.String },
  HoveredRow: { id: Schema.String },
  Prerender: { puuid: Schema.String, period: Schema.String },
  ToggledPool: {},
  ToggledGames: {},
  PickedRole: { value: Schema.String },
  PickedChampion: { value: Schema.String },
  ToggledAllMetrics: {},
  OpenedPalette: { mode: Schema.String },
  ClosedPalette: {},
  PickedCommand: { id: Schema.String },
  OpenedMenu: {},
  ClosedMenu: {},
  OpenedExport: {},
  ClosedExport: {},
  ToggledWatch: { puuid: Schema.String, riotId: Schema.String },
  LoadedWatch: { key: Schema.String, players: Schema.Any },
  LoadedWatchlist: { list: Schema.Any },
  FocusedWindow: {},
  MarkedSeen: {},
  ExportedWatch: {},
  PickedImport: { file: Schema.Any },
  ImportedWatch: { text: Schema.String },
  FailedImport: {},
  ClosedToast: { key: Schema.String },
  Ignored: {}
})
export const M = Msg

class Go extends Command.Service<Go>()("pinkward/Go", { args: { hash: Schema.String }, success: Msg }) {
  static readonly layer = this.toLayer(({ hash }) =>
    Effect.sync(() => {
      if (location.hash !== hash) location.hash = hash
      return Msg.Ignored()
    })
  )
}

class LoadScreen extends Command.Service<LoadScreen>()("pinkward/LoadScreen", {
  args: { screen: Schema.String },
  success: Msg
}) {
  static readonly layer = this.toLayer(({ screen }) =>
    Effect.tryPromise({
      try: () => loadScreen(screen as ScreenName),
      catch: (e) => new NetworkError({ url: screen, reason: e instanceof Error ? e.message : String(e) })
    }).pipe(
      Effect.map(() => Msg.LoadedScreen({ screen })),
      Effect.catch((error) => Effect.succeed(Msg.FailedLoad({ error })))
    )
  )
}

const load = <T>(r: Resource<T>, ok: (value: T) => typeof Msg.Type) =>
  swr<T, typeof Msg.Type>(r, ok, (error) => Msg.FailedLoad({ error }))

/** The metric catalog and its categories. */
class LoadCatalog extends Command.Service<LoadCatalog>()("pinkward/LoadCatalog", {
  args: {},
  success: Msg,
  stream: true,
  mode: "switch"
}) {
  static readonly layer = this.toLayer(viaApi.stream(() => load(catalog, (c) => Msg.LoadedCatalog({ catalog: c }))))
}

// The loads below are streams (`swr`): the kept answer at once, then the server's if it changed. `switch`: a new
// load cuts the previous one of its kind (its request is aborted), so a late answer never covers a newer one.

/** The players the palette and the duo links know: the most played, whatever the scouting filters. */
class LoadDirectory extends Command.Service<LoadDirectory>()("pinkward/LoadDirectory", {
  args: { period: Schema.String },
  success: Msg,
  stream: true,
  mode: "switch"
}) {
  static readonly layer = this.toLayer(viaApi.stream(({ period }: { readonly period: string }) =>
    load(
      players({
        period,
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
      (page) => Msg.LoadedDirectory({ players: page.players })
    )
  ))
}

/** The rows the scouting table asks for at a time. */
export const PAGE_SIZE = 50

const ListArgs = {
  seq: Schema.Number,
  /** The watchlist filter: its puuids (see `PlayersQuery.ids`), null when off. */
  ids: Schema.NullOr(Schema.String),
  period: Schema.String,
  role: Schema.String,
  q: Schema.String,
  tracked: Schema.Boolean,
  champion: Schema.String,
  tier: Schema.String,
  lp_min: Schema.String,
  lp_max: Schema.String,
  sort: Schema.String,
  dir: Schema.String,
  offset: Schema.Number
}

/** What a list answers for, whatever the page: the table is stale while the rows shown have another key. */
export const listKey = (a: Omit<PlayersQuery, "limit" | "offset">) =>
  [a.period, a.role, a.q, a.tracked ? "1" : "", a.champion, a.tier, a.lp_min, a.lp_max, a.sort, a.dir, a.ids ?? "-"]
    .join("|")

/** One page of the scouting table. `seq` tells the answer of the latest request from a stale one. */
class LoadList extends Command.Service<LoadList>()("pinkward/LoadList", {
  args: ListArgs,
  success: Msg,
  stream: true,
  mode: "switch"
}) {
  static readonly layer = this.toLayer(viaApi.stream(
    (
      { champion, dir, ids, lp_max, lp_min, offset, period, q, role, seq, sort, tier, tracked }: Schema.Struct<
        typeof ListArgs
      >["Type"]
    ) => {
      const query = {
        period,
        role,
        q,
        tracked,
        champion,
        tier,
        lp_min,
        lp_max,
        sort,
        dir: dir === "asc" ? "asc" as const : "desc" as const,
        ...(ids === null ? {} : { ids })
      }
      return load(
        players({ ...query, limit: PAGE_SIZE, offset }),
        (page) => Msg.LoadedList({ seq, key: listKey(query), players: page.players, total: page.total, offset })
      )
    }
  ))
}

/** A player sheet for one set of filters. */
export const detailKey = (puuid: string, period: string, role: string, champion: string) =>
  `${puuid}|${period}|${role}|${champion}`

/** `lane`: where the sheet shows ("player", or "a" and "b" side by side): a new load cuts the previous of its lane. */
class LoadDetail extends Command.Service<LoadDetail>()("pinkward/LoadDetail", {
  args: {
    lane: Schema.String,
    puuid: Schema.String,
    period: Schema.String,
    role: Schema.String,
    champion: Schema.String
  },
  success: Msg,
  stream: true,
  mode: "switch",
  group: ["lane"]
}) {
  static readonly layer = this.toLayer(viaApi.stream((
    { champion, period, puuid, role }: { puuid: string; period: string; role: string; champion: string }
  ) =>
    load(
      player(puuid, { period, role, champion }),
      (detail) => Msg.LoadedDetail({ key: detailKey(puuid, period, role, champion), puuid, detail })
    )
  ))
}

class LoadContext extends Command.Service<LoadContext>()("pinkward/LoadContext", {
  args: { puuid: Schema.String, period: Schema.String },
  success: Msg,
  stream: true,
  mode: "switch"
}) {
  static readonly layer = this.toLayer(viaApi.stream(({ period, puuid }: { puuid: string; period: string }) =>
    load(
      playerContext(puuid, period),
      (context) => Msg.LoadedContext({ key: `${puuid}|${period}`, context })
    )
  ))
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

/** The champions' display names, loaded once at startup in the background; screens fall back to Riot's names. */
class LoadChampionNames extends Command.Service<LoadChampionNames>()("pinkward/LoadChampionNames", {
  args: {},
  success: Msg
}) {
  static readonly layer = this.toLayer(
    viaApi.effect(() => Effect.map(championNames, (names) => Msg.LoadedChampionNames({ names })))
  )
}

/**
 * Loads the sheet of the hovered row ahead of the click; hovering another row cuts it. Then, while the pointer still
 * rests on the row and the browser is idle, asks for the sheet to be drawn ahead (`Prerender`): drawing it is the
 * longest part of opening it. Never while a request of the user is on its way.
 */
class Prefetch extends Command.Service<Prefetch>()("pinkward/Prefetch", {
  args: { puuid: Schema.String, period: Schema.String },
  success: Msg,
  mode: "switch"
}) {
  static readonly layer = this.toLayer(
    viaApi.effect(({ period, puuid }: { puuid: string; period: string }) =>
      Effect.gen(function*() {
        const start = performance.now()
        yield* Effect.sleep(HOVER_DELAY)
        if (!(yield* prefetchPlayer(puuid, period))) return Msg.Ignored()
        const wait = PRERENDER_AFTER - (performance.now() - start)
        if (wait > 0) yield* Effect.sleep(wait)
        yield* idle(300)
        return pointerOnRow() && !userWaiting() ? Msg.Prerender({ puuid, period }) : Msg.Ignored()
      })
    )
  )
}

class LoadRatings extends Command.Service<LoadRatings>()("pinkward/LoadRatings", { args: {}, success: Msg }) {
  static readonly layer = this.toLayer(
    viaApi.effect(() => Effect.map(ratingCatalog, (ratings) => Msg.LoadedRatings({ ratings })))
  )
}

/**
 * The champions of the scouting picker: those played in the period and role, named by Community Dragon. Without the
 * list, the picker is just empty.
 */
class LoadChampions extends Command.Service<LoadChampions>()("pinkward/LoadChampions", {
  args: { period: Schema.String, role: Schema.String },
  success: Msg,
  stream: true,
  mode: "switch"
}) {
  static readonly layer = this.toLayer(
    viaApi.stream(({ period, role }: { period: string; role: string }) =>
      Stream.unwrap(Effect.map(
        championNames,
        (names) =>
          swr(
            championsPlayed(period, role),
            (played) => Msg.LoadedChampions({ champions: championRefs(played, names) }),
            () => Msg.LoadedChampions({ champions: [] })
          )
      ))
    )
  )
}

/** Writes the scouting filters in the address, in place: a link to the page opens the same table. */
class ReplaceUrl extends Command.Service<ReplaceUrl>()("pinkward/ReplaceUrl", {
  args: { hash: Schema.String },
  success: Msg
}) {
  static readonly layer = this.toLayer(({ hash }) =>
    Effect.sync(() => {
      if (location.hash !== hash) history.replaceState(history.state, "", hash)
      return Msg.Ignored()
    })
  )
}

// ---- The watchlist ------------------------------------------------------------------------------

/** The most players the watchlist screen asks for at once (the API's page limit). */
const WATCH_MAX = 500

/** The watched players, over the longest period: what moved is measured there (games add up). */
export const watchQuery = (ids: string, period: string): PlayersQuery => ({
  period,
  role: "",
  q: "",
  tracked: false,
  champion: "",
  tier: "",
  lp_min: "",
  lp_max: "",
  sort: "lp",
  dir: "desc",
  limit: WATCH_MAX,
  offset: 0,
  ids
})

class LoadWatch extends Command.Service<LoadWatch>()("pinkward/LoadWatch", {
  args: { ids: Schema.String, period: Schema.String },
  success: Msg,
  stream: true,
  mode: "switch"
}) {
  static readonly layer = this.toLayer(
    viaApi.stream(({ ids, period }: { ids: string; period: string }) =>
      load(players(watchQuery(ids, period)), (page) => Msg.LoadedWatch({ key: ids, players: page.players }))
    )
  )
}

class SaveWatch extends Command.Service<SaveWatch>()("pinkward/SaveWatch", {
  args: { list: Schema.Any },
  success: Msg
}) {
  static readonly layer = this.toLayer(({ list }) =>
    Effect.sync(() => {
      writeWatchlist(list as Watchlist)
      return Msg.Ignored()
    })
  )
}

/** The list as another tab may have left it: read again when the window comes back. */
class ReadWatch extends Command.Service<ReadWatch>()("pinkward/ReadWatch", { args: {}, success: Msg }) {
  static readonly layer = this.toLayer(() => Effect.sync(() => Msg.LoadedWatchlist({ list: readWatchlist() })))
}

class ExportWatch extends Command.Service<ExportWatch>()("pinkward/ExportWatch", {
  args: { text: Schema.String, filename: Schema.String },
  success: Msg
}) {
  static readonly layer = this.toLayer(({ filename, text }) =>
    Effect.sync(() => {
      const url = URL.createObjectURL(new Blob([text], { type: "application/json" }))
      const a = document.createElement("a")
      a.href = url
      a.download = filename
      a.click()
      setTimeout(() => URL.revokeObjectURL(url), 1000)
      return Msg.Ignored()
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

export {
  DismissToast,
  ExportWatch,
  Go,
  ImportWatch,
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
  Prefetch,
  ReadWatch,
  ReplaceUrl,
  SaveWatch
}

// ---- Routes ------------------------------------------------------------------------------------

export type Route =
  | { readonly name: "scouting" }
  | { readonly name: "player"; readonly id: string }
  | { readonly name: "compare"; readonly a: string; readonly b: string }
  | { readonly name: "page"; readonly path: string }
  | { readonly name: "watch" }

/** `#/`, `#/player/<puuid>`, `#/compare/<a>/<b>`, `#/watch`, `#/<path>` of a page (`pages.ts`). Anything else is the scouting screen. */
export const parseRoute = (hash: string): Route => {
  const [head, x, y] = hash.replace(/^#\/?/, "").split("?")[0]!.split("/")
  if (head === "player" && x) return { name: "player", id: x }
  if (head === "compare" && x && y) return { name: "compare", a: x, b: y }
  if (head !== undefined && pageAt(head) !== undefined) return { name: "page", path: head }
  if (head === "watch") return { name: "watch" }
  return { name: "scouting" }
}

export const playerHash = (id: string) => `#/player/${id}`
export const compareHash = (a: string, b: string) => `#/compare/${a}/${b}`
export const WATCH_HASH = "#/watch"

/** The type of the application's messages (what the views produce). */
export type AppMsg = typeof Msg.Type
