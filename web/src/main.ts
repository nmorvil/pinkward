// The entry module: mounts the application with the platform layers (the router on the address's fragment, the API,
// the watchlist's storage). Everything else is provided by the components that use it.
import "./design/base.css"
import "./ui/Surface.css"
import "./i18n/boot.ts"
import { BrowserHost, BrowserRouter } from "@effect/ui/html"
import { Effect, Layer } from "effect"
import { ApiLive } from "./data/api.ts"
import { WatchStoreLive } from "./data/watch.ts"
import { mockMode } from "./mode.ts"
import { App, appProps } from "./screens/App.ts"
import { AppRoute } from "./screens/routes.ts"

// The fonts come in subsets by script (`unicode-range`): a subset is fetched the first time a text needs it (a player
// name in Greek or Cyrillic), and the whole page is laid out again when it arrives, in the middle of a click. Every
// subset is fetched once the page is idle instead: one character of each.
const SUBSETS = "Łơαἀжѣ─"
const FontSubsets = Layer.effectDiscard(Effect.sync(() => {
  const load = () => {
    for (const family of ["Inter Variable", "Geist Mono Variable"]) void document.fonts.load(`1em "${family}"`, SUBSETS)
  }
  if (typeof requestIdleCallback === "function") requestIdleCallback(load, { timeout: 3000 })
  else setTimeout(load, 1000)
}))

// The demo server's mode meta or `?mock=1`: the bundled snapshot answers instead of the server (its code loads only
// then).
const ApiLayer = mockMode()
  ? Layer.unwrap(Effect.promise(() => import("./data/mock.ts")).pipe(Effect.map((m) => m.ApiMock)))
  : ApiLive

// The router follows the address (`#/player/<puuid>`) and announces the new screen's title; the screens keep their
// own scroll areas, and `Parked` in `shell-commands.ts` moves focus to the active screen (the router's own focus
// does not see the parked screens).
// The site's address alone opens the home page; "#/" stays the Scouting table (its filters live in that address).
if (location.hash === "") history.replaceState(null, "", "#/home")

const RouterLayer = BrowserRouter.layerHash({ routes: AppRoute, scroll: false, focus: false, announce: true })

const Main = BrowserHost.mount(App, appProps, document.getElementById("root")!).pipe(
  Layer.provide(Layer.mergeAll(RouterLayer, ApiLayer, WatchStoreLive)),
  Layer.merge(FontSubsets)
)

Layer.launch(Main).pipe(Effect.runFork)
