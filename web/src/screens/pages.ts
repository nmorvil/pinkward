// Pages: screens that live on their own, each one a self-contained Effect UI component (its own model, messages and
// loads), reached at `#/<path>` (the `Page` route of `routes.ts`), listed in the sidebar and the command palette, and
// loaded on first visit (`Component.lazy`). Adding a screen to Pinkward is adding a file and one entry here: see
// `docs/GUIDE.md`, "Change the screens", and `examples/metricsPage.ts`.
// The scouting table, the player sheet, the comparison and the watchlist are wired in `App.ts`.
import { Component } from "@effect/ui"
import { loadMessageAreas, t } from "../i18n/index.ts"
import type { IconName } from "../ui/index.ts"

export interface Page {
  /** The page is at `#/<path>`. */
  readonly path: string
  readonly label: () => string
  readonly icon: IconName
  /** The sidebar section: `main` under the scouting screens, `library` at the bottom. */
  readonly section: "main" | "library"
  /** Drawn without the sidebar and the top bar (the showcase). */
  readonly bare?: boolean
  /** Loads the page's component (a component without props), on first visit. */
  readonly load: () => Promise<Component.Any>
}

// The showcase of the UI library is a tool for whoever changes the interface: `npm run dev` serves it at `#/kit`, a
// production build leaves it out (Vite drops the branch, the chunk is not even built).
const KIT: ReadonlyArray<Page> = import.meta.env.DEV ?
  [{
    path: "kit",
    label: () => t("app.kit"),
    icon: "columns",
    section: "library",
    bare: true,
    load: async () => {
      await loadMessageAreas()
      return (await import("../kit/Kit.ts")).Kit
    }
  }]
  : []

export const PAGES: ReadonlyArray<Page> = [...KIT]

export const pageAt = (path: string) => PAGES.find((p) => p.path === path)

const lazies = new Map<string, Component.Lazy<{}, never>>()

/** The page's component, loaded on first render (its `fallback` shows meanwhile). */
export const pageComponent = (page: Page) => {
  let lazy = lazies.get(page.path)
  if (lazy === undefined) {
    lazies.set(page.path, lazy = Component.lazy(page.path, page.load) as unknown as Component.Lazy<{}, never>)
  }
  return lazy
}
