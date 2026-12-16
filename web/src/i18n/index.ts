// The only place user-facing text and number formats come from.
// Every displayed string is a key of the English dictionary (`lang/en/`); other languages are folders of `lang/`,
// typed against it. Strings may hold `{name}` placeholders, filled by `t("key", { name })`.
import en from "./lang/en/index.ts"

type Literal = typeof en.messages
/** What every language provides: the keys of the English dictionary. */
export type Messages = Record<keyof Literal, string>
export type Key = keyof Literal

type ParamsOf<S extends string> = S extends `${string}{${infer P}}${infer R}` ?
  { readonly [K in P | keyof ParamsOf<R>]: string | number }
  : {}
type Args<K extends Key> = keyof ParamsOf<Literal[K] & string> extends never ? []
  : [params: ParamsOf<Literal[K] & string>]
type PlainKey = { [K in Key]: Args<K> extends [] ? K : never }[Key]

export interface Language {
  /** A BCP 47 tag: drives number and date formats (`Intl`). */
  readonly locale: string
  readonly messages: Messages
}

// Every folder of `lang/` is a language: `lang/<name>/index.ts` registers it, so adding a language is adding a
// folder. The showcase's texts (`kit.ts`, `maps.ts`) load with its screen (`loadMessageAreas`). Glob patterns must be
// literals for Vite to expand them.
const languageFiles = import.meta.glob<{ default: Language }>("./lang/*/index.ts", { eager: true })
const folderOf = (path: string) => path.split("/")[2]!
const registry = Object.entries(languageFiles).map(([path, m]) => ({ folder: folderOf(path), language: m.default }))
// Only the showcase reads them, and it is only in development builds (`screens/pages.ts`).
const areaFiles = import.meta.env.DEV
  ? import.meta.glob<Record<string, Record<string, string>>>("./lang/*/{kit,maps}.ts")
  : {}

// The language is chosen once, before the first screen is drawn (`boot.ts`), and `t()` is called from pure view
// functions: a module global is the simplest correct place for it.
let current: Language = en
let currentFolder = "en"

/** Picks the language whose tag (or its first part) matches `tag`; English when none does. */
export const useLanguage = (tag: string | undefined) => {
  const wanted = tag?.toLowerCase()
  const found = registry.find((l) => l.language.locale.toLowerCase() === wanted)
    ?? registry.find((l) => l.language.locale.toLowerCase().split("-")[0] === wanted?.split("-")[0])
  current = found?.language ?? en
  currentFolder = found?.folder ?? "en"
  document.documentElement.lang = current.locale
}

export const locale = () => current.locale

/** Case- and accent-insensitive form of a search text. */
export const fold = (s: string) => s.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase()

const areasOf = async (folder: string) => {
  const shards = await Promise.all(
    Object.entries(areaFiles).filter(([path]) => folderOf(path) === folder).map(([, load]) => load())
  )
  return Object.assign({}, ...shards.flatMap((module) => Object.values(module))) as Record<string, string>
}
const areaPromises = new Map<string, Promise<void>>()
const loadedAreas = new Set<string>()

/** Loads the showcase and two-dimensional chart texts (only the screens that use them need them). A language without
 * them falls back to English. */
export const loadMessageAreas = (): Promise<void> => {
  const folder = currentFolder
  if (loadedAreas.has(folder)) return Promise.resolve()
  let promise = areaPromises.get(folder)
  if (promise === undefined) {
    promise = Promise.all([areasOf("en"), folder === "en" ? {} : areasOf(folder)]).then(([fallback, own]) => {
      loadedAreas.add(folder)
      Object.assign(current.messages as Record<string, string>, fallback, own)
    }).finally(() => areaPromises.delete(folder))
    areaPromises.set(folder, promise)
  }
  return promise
}

/** Whether `key` is in the dictionary, for a runtime key such as a metric's unit. */
export const hasKey = (key: string): key is PlainKey => key in en.messages

/** The text for `key`, with its placeholders filled. */
export const t = <K extends Key>(key: K, ...args: Args<K>): string => {
  const params = (args[0] ?? {}) as Record<string, string | number>
  return String(current.messages[key]).replace(/\{(\w+)\}/g, (_, name: string) => String(params[name] ?? `{${name}}`))
}

const formats = new Map<string, Intl.NumberFormat>()
/** A number in the current locale, with a fixed count of decimals. */
export const num = (n: number, decimals = 0) => {
  const k = `${current.locale}:${decimals}`
  let f = formats.get(k)
  if (f === undefined) {
    formats.set(
      k,
      f = new Intl.NumberFormat(current.locale, { minimumFractionDigits: decimals, maximumFractionDigits: decimals })
    )
  }
  return f.format(n)
}

// Building an `Intl` formatter costs far more than using one: each is built once per locale and options.
const dateFormats = new Map<string, Intl.DateTimeFormat>()
/** A date in the current locale. */
export const date = (d: Date | number, options: Intl.DateTimeFormatOptions = { dateStyle: "medium" }) => {
  const k = `${current.locale}:${JSON.stringify(options)}`
  let f = dateFormats.get(k)
  if (f === undefined) dateFormats.set(k, f = new Intl.DateTimeFormat(current.locale, options))
  return f.format(d)
}

const ordinals = new Map<string, Intl.PluralRules>()
/** An ordinal rank for percentiles: "84th" in English, "84e" in French (the suffix lives in the dictionary). */
export const ordinal = (n: number) => {
  let rules = ordinals.get(current.locale)
  if (rules === undefined) {
    ordinals.set(current.locale, rules = new Intl.PluralRules(current.locale, { type: "ordinal" }))
  }
  const rule = rules.select(n)
  return t(`ordinal.${rule}` as Key & `ordinal.${string}`, { n: num(n) } as never)
}
