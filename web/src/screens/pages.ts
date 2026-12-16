// Pages: screens that live on their own, each one a self-contained Effect UI component (its own model, messages and
// loads), reached at `#/<path>` (the `Page` route of `routes.ts`), listed in the sidebar and the command palette, and
// loaded on first visit (`Component.lazy`). Adding a screen to Pinkward is adding a file and one entry here: see
// `docs/GUIDE.md`, "Change the screens", and `examples/metricsPage.ts`.
// The scouting table, the player sheet, the comparison and the watchlist are wired in `App.ts`.
import { Component } from "@effect/ui"
import type { Html } from "@effect/ui/html"
import { loadMessageAreas, t } from "../i18n/index.ts"
import type { IconName } from "../ui/index.ts"

/** A page is a self-contained HTML component without props or events. */
// oxlint-disable-next-line typescript/no-explicit-any -- pages differ by model and message
type PageComponent = Component.Component<string, {}, any, any, never, never, Html.Elements>

export interface Page {
  /** The page is at `#/<path>`. */
  readonly path: string
  readonly label: () => string
  readonly icon: IconName
  /** The sidebar section: `main` under the scouting screens, `library` at the bottom. */
  readonly section: "main" | "library"
  /** Drawn without the sidebar and the top bar (the showcase). */
  readonly bare?: boolean
  /** Loads the page's component, on first visit. */
  readonly load: () => Promise<PageComponent>
}

/** The component library's showcase: development only (`npm run dev`), left out of the production build. */
const KIT: Page = {
  path: "kit",
  label: () => t("app.kit"),
  icon: "columns",
  section: "library",
  bare: true,
  load: async () => {
    await loadMessageAreas()
    return (await import("../kit/Kit.ts")).Kit
  }
}

export const PAGES: ReadonlyArray<Page> = [...(import.meta.env.DEV ? [KIT] : [])]

export const pageAt = (path: string) => PAGES.find((p) => p.path === path)

const lazies = new Map<string, Component.Lazy<{}, never>>()

/** The page's component, loaded on first render (its `fallback` shows meanwhile). */
export const pageComponent = (page: Page) => {
  let lazy = lazies.get(page.path)
  if (lazy === undefined) {
    lazies.set(page.path, lazy = Component.lazy(page.path, page.load))
  }
  return lazy
}
