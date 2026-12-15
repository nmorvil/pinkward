// The only place user-facing text and number formats come from.
// Every displayed string is a key of the English dictionary (`lang/en.ts`); other languages are other files in
// `lang/`, typed against it. Strings may hold `{name}` placeholders, filled by `t("key", { name })`.
import en from "./lang/en.ts"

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

// Every language file of `lang/` registers itself: adding a language is adding a file. The area shards are not
// languages (they have no locale): the showcase's texts load with its screen (`loadMessageAreas`). The glob
// patterns must be literals for Vite to expand them.
const registry = Object.values(import.meta.glob<{ default: Language }>([
  "./lang/*.ts",
  "!./lang/charts.ts",
  "!./lang/charts.fr.ts",
  "!./lang/kit.ts",
  "!./lang/kit.fr.ts",
  "!./lang/maps.ts",
  "!./lang/maps.fr.ts",
  "!./lang/screens.ts",
  "!./lang/screens.fr.ts",
  "!./lang/ui.ts",
  "!./lang/ui.fr.ts"
], { eager: true })).map((m) => m.default).filter((l): l is Language => l?.locale !== undefined)

let current: Language = en

/** Picks the language whose tag (or its first part) matches `tag`; English when none does. */
export const useLanguage = (tag: string | undefined) => {
  const wanted = tag?.toLowerCase()
  current = registry.find((l) => l.locale.toLowerCase() === wanted)
    ?? registry.find((l) => l.locale.toLowerCase().split("-")[0] === wanted?.split("-")[0])
    ?? en
  document.documentElement.lang = current.locale
}

export const languages = () => registry.map((l) => l.locale)
export const locale = () => current.locale

const areaLoaders = {
  en: async () => {
    const [kit, maps] = await Promise.all([import("./lang/kit.ts"), import("./lang/maps.ts")])
    return { ...kit.kit, ...maps.maps }
  },
  fr: async () => {
    const [kit, maps] = await Promise.all([import("./lang/kit.fr.ts"), import("./lang/maps.fr.ts")])
    return { ...kit.kit, ...maps.maps }
  }
} as const
const areaPromises = new Map<keyof typeof areaLoaders, Promise<void>>()
const loadedAreas = new Set<keyof typeof areaLoaders>()

/** Loads the showcase and two-dimensional chart texts (only the screens that use them need them). */
export const loadMessageAreas = (): Promise<void> => {
  const lang: keyof typeof areaLoaders = current.locale.toLowerCase().startsWith("fr") ? "fr" : "en"
  if (loadedAreas.has(lang)) return Promise.resolve()
  let promise = areaPromises.get(lang)
  if (promise === undefined) {
    promise = areaLoaders[lang]().then((messages) => {
      loadedAreas.add(lang)
      Object.assign(current.messages as Record<string, string>, messages)
    }).finally(() => areaPromises.delete(lang))
    areaPromises.set(lang, promise)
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
