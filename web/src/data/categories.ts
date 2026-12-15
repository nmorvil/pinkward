// The metric categories, in display order, with their labels. They are declared on the server
// (`metrics/categories.toml`) and arrive with the metric catalog (`metrics()` in `api.ts`), translated.
export interface ApiCategory {
  readonly id: string
  readonly label: string
  /** The label in the other languages, by language tag. */
  readonly i18n?: Readonly<Record<string, { readonly label?: string }>>
}

let current: ReadonlyArray<ApiCategory> = []

/** Called by `metrics()` once the categories are loaded and translated. */
export const setCategories = (all: ReadonlyArray<ApiCategory>) => {
  current = all
}

/** The category ids, in display order. */
export const categoryIds = (): ReadonlyArray<string> => current.map((c) => c.id)

export const categoryLabel = (id: string) => current.find((c) => c.id === id)?.label ?? id
