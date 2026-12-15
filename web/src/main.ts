import "./design/base.css"
import "./ui/Surface.css"
import "./i18n/boot.ts"
import { BrowserHost } from "@effect/ui/html"
import { Effect, Layer } from "effect"
import { ApiLive } from "./data/api.ts"
import { App } from "./screens/App.ts"

// The router reads the address hash: every change reaches the app as a document event.
addEventListener("hashchange", () => document.dispatchEvent(new CustomEvent("app:route", { detail: location.hash })))

// The fonts come in subsets by script (`unicode-range`): a subset is fetched the first time a text needs it (a player
// name in Greek or Cyrillic), and the whole page is laid out again when it arrives, in the middle of a click. Every
// subset is fetched once the page is idle instead: one character of each.
const SUBSETS = "\u0141\u01a1\u03b1\u1f00\u0436\u0463\u2500"
const preloadFonts = () => {
  for (const family of ["Inter Variable", "Geist Mono Variable"]) void document.fonts.load(`1em "${family}"`, SUBSETS)
}
if (typeof requestIdleCallback === "function") requestIdleCallback(preloadFonts, { timeout: 3000 })
else setTimeout(preloadFonts, 1000)

// `?mock=1`: the bundled snapshot answers instead of the server (its code loads only then).
const ApiLayer = new URLSearchParams(location.search).get("mock") === "1"
  ? Layer.unwrap(Effect.promise(() => import("./data/mock.ts")).pipe(Effect.map((m) => m.ApiMock)))
  : ApiLive

const Main = BrowserHost.mount(App, {}, document.getElementById("root")!).pipe(Layer.provide(ApiLayer))

Layer.launch(Main).pipe(Effect.runFork)
