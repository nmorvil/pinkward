import { loadMessageAreas } from "../i18n/index.ts"
import type * as Kit from "../kit/Kit.ts"
import type * as Palette from "../ui/CommandPalette.ts"
import type * as Compare from "./compare.ts"
import type * as Player from "./player.ts"
import type * as Watch from "./watch.ts"

type Modules = {
  readonly player: typeof Player
  readonly compare: typeof Compare
  readonly watch: typeof Watch
  readonly kit: typeof Kit
  readonly palette: typeof Palette
}
export type ScreenName = keyof Modules

const cache: { [K in ScreenName]?: Modules[K] } = {}
const pending: { [K in ScreenName]?: Promise<void> } = {}

const loaders: { readonly [K in ScreenName]: () => Promise<Modules[K]> } = {
  player: () => import("./player.ts"),
  compare: () => import("./compare.ts"),
  watch: () => import("./watch.ts"),
  kit: async () => {
    await loadMessageAreas()
    return import("../kit/Kit.ts")
  },
  palette: () => import("../ui/CommandPalette.ts")
}

/** Loads a screen's module once, on demand. */
export const loadScreen = (name: ScreenName): Promise<void> => {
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
export const loadedScreen = <K extends ScreenName>(name: K): Modules[K] | undefined => cache[name]
