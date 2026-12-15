import type * as Palette from "../ui/CommandPalette.ts"
import type * as Compare from "./compare.ts"
import { loadPage } from "./pages.ts"
import type * as Player from "./player.ts"
import type * as Watch from "./watch.ts"

type Modules = {
  readonly player: typeof Player
  readonly compare: typeof Compare
  readonly watch: typeof Watch
  readonly palette: typeof Palette
}
type ModuleName = keyof Modules
/** A module of `Modules`, or `page:<path>` for a page of `pages.ts`. */
export type ScreenName = ModuleName | `page:${string}`

const cache: { [K in ModuleName]?: Modules[K] } = {}
const pending: { [K in ModuleName]?: Promise<void> } = {}

const loaders: { readonly [K in ModuleName]: () => Promise<Modules[K]> } = {
  player: () => import("./player.ts"),
  compare: () => import("./compare.ts"),
  watch: () => import("./watch.ts"),
  palette: () => import("../ui/CommandPalette.ts")
}

/** Loads a screen's module once, on demand. */
export const loadScreen = (name: ScreenName): Promise<void> => {
  if (name.startsWith("page:")) return loadPage(name.slice("page:".length))
  return loadModule(name as ModuleName)
}

const loadModule = (name: ModuleName): Promise<void> => {
  if (cache[name] !== undefined) return Promise.resolve()
  const inFlight = pending[name]
  if (inFlight !== undefined) return inFlight
  const promise = loaders[name]().then((module) => {
    ;(cache as Record<string, unknown>)[name] = module
  }).finally(() => {
    delete pending[name]
  })
  pending[name] = promise
  return promise
}

/** The screen's module once loaded, undefined before. */
export const loadedScreen = <K extends ModuleName>(name: K): Modules[K] | undefined => cache[name]
