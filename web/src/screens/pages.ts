// Pages: screens that live on their own, each one a self-contained Effect UI component (its own model, messages and
// loads), reached at `#/<path>`, listed in the sidebar and the command palette. Adding a screen to Pinkward is adding a
// file and one entry here: see `docs/GUIDE.md`, "Change the screens", and `examples/metricsPage.ts`.
// The scouting table, the player sheet, the comparison and the watchlist share the application's state and are
// wired in `App.ts`.
import type { View } from "@effect/ui"
import type { Html } from "@effect/ui/html"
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
  /** Loads the page's code on first visit and returns its view. */
  readonly load: () => Promise<<M>(h: Html.H<M>) => View.Children<M, never>[number]>
}

export const PAGES: ReadonlyArray<Page> = [
  {
    path: "kit",
    label: () => t("app.kit"),
    icon: "columns",
    section: "library",
    bare: true,
    load: async () => {
      await loadMessageAreas()
      const { Kit } = await import("../kit/Kit.ts")
      return (h) => Kit(h, { key: "kit" })
    }
  }
]

export const pageAt = (path: string) => PAGES.find((p) => p.path === path)

const views = new Map<string, <M>(h: Html.H<M>) => View.Children<M, never>[number]>()

/** Loads a page's code once. */
export const loadPage = async (path: string) => {
  const page = pageAt(path)
  if (page !== undefined && !views.has(path)) views.set(path, await page.load())
}

/** The page's view once loaded, undefined before. */
export const loadedPage = (path: string) => views.get(path)
