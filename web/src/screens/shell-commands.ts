// The shell's Commands and mounts: the API loads of the shell, the prefetch and preloads, the watchlist's storage,
// export and import, the toast timer, and the mounted screen that parks the inactive ones.
import { Command, Component, Mount, UiSchema } from "@effect/ui"
import { Effect, Schema, Stream } from "effect"
import {
  type ApiChampionRef,
  ApiPlayer,
  ApiRatingInfo,
  Catalog,
  catalog,
  type ChampionNames,
  championNames,
  prefetchPlayer,
  ratingCatalog,
  swr,
  userWaiting,
  viaApi
} from "../data/api.ts"
import { ApiError } from "../data/errors.ts"
import { type Watchlist, WatchStore } from "../data/watch.ts"
import { pointerOnRow } from "../ui/DataTable.ts"
import { typed } from "../ui/typed.ts"
import { AppRoute } from "./routes.ts"
import { CommandPalette, ComparePage, PlayerSheet } from "./shell.ts"

export const Msg = UiSchema.TaggedEnum({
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

export class LoadCatalog extends Command.Service<LoadCatalog>()("pinkward/LoadCatalog", {
  args: {},
  success: Msg,
  stream: true,
  mode: "switch"
}) {
  static readonly layer = this.toLayer(
    viaApi.stream(() => swr(catalog, (c) => Msg.LoadedCatalog({ catalog: c }), (error) => Msg.Failed({ error })))
  )
}

export class LoadRatings extends Command.Service<LoadRatings>()("pinkward/LoadRatings", { args: {}, success: Msg }) {
  static readonly layer = this.toLayer(
    viaApi.effect(() =>
      ratingCatalog.pipe(
        Effect.map((ratings) => Msg.LoadedRatings({ ratings })),
        Effect.catch((error) => Effect.succeed(Msg.Failed({ error })))
      )
    )
  )
}

/** The champions' display names, loaded once at startup in the background; screens fall back to Riot's names. */
export class LoadChampionNames extends Command.Service<LoadChampionNames>()("pinkward/LoadChampionNames", {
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
export class Prefetch extends Command.Service<Prefetch>()("pinkward/Prefetch", {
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
export class Preload extends Command.Service<Preload>()("pinkward/Preload", {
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

export class SaveWatch extends Command.Service<SaveWatch>()("pinkward/SaveWatch", {
  args: { list: typed<Watchlist>() },
  success: Component.Noop
}) {
  static readonly layer = this.toLayer(
    viaStore((s, { list }: { list: Watchlist }) => Effect.as(s.write(list), Component.noop))
  )
}

/** The list as another tab may have left it: read again when the window comes back. */
export class ReadWatch extends Command.Service<ReadWatch>()("pinkward/ReadWatch", { args: {}, success: Msg }) {
  static readonly layer = this.toLayer(viaStore((s) => Effect.map(s.read, (list) => Msg.LoadedWatchlist({ list }))))
}

export class ExportWatch extends Command.Service<ExportWatch>()("pinkward/ExportWatch", {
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

export class ImportWatch extends Command.Service<ImportWatch>()("pinkward/ImportWatch", {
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

export class DismissToast extends Command.Service<DismissToast>()("pinkward/DismissToast", {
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
export const Parked = Mount.make(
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
