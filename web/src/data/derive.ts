// What the screens compute from the API: roles, ranks, formatted values, category averages, series.
import { hasKey, num, t } from "../i18n/index.ts"
import type { Metric, Role, Series, Tier } from "../ui/index.ts"
import type { ApiMetric, ApiMetricStat, ApiPlayer, ApiRating, ApiRatingInfo } from "./api.ts"

/** Below this many games a percentile is not shown (the engine ranks players with at least this many, too). */
export const MIN_GAMES = 10

/** The categories, in display order. The metrics of each come from the catalog. */
export const CATEGORIES = [
  "lane",
  "combat",
  "survival",
  "objectives",
  "vision",
  "economy",
  "profile",
  "impact"
] as const
export type Category = (typeof CATEGORIES)[number]

const ROLE_OF: Record<string, Role> = { TOP: "TOP", JUNGLE: "JUNGLE", MIDDLE: "MID", BOTTOM: "BOT", UTILITY: "SUPPORT" }
export const API_ROLE: Record<Role, string> = {
  TOP: "TOP",
  JUNGLE: "JUNGLE",
  MID: "MIDDLE",
  BOT: "BOTTOM",
  SUPPORT: "UTILITY"
}
export const toRole = (r: string | null | undefined): Role | undefined => (r == null ? undefined : ROLE_OF[r])

export const splitId = (riotId: string) => {
  const i = riotId.lastIndexOf("#")
  return i < 0 ? { name: riotId, tag: "" } : { name: riotId.slice(0, i), tag: riotId.slice(i + 1) }
}

const TIERS: ReadonlyArray<Tier> = [
  "CHALLENGER",
  "GRANDMASTER",
  "MASTER",
  "DIAMOND",
  "EMERALD",
  "PLATINUM",
  "GOLD",
  "SILVER",
  "BRONZE",
  "IRON"
]
export const toTier = (s: string | null | undefined): Tier => TIERS.find((x) => x === s) ?? "MASTER"
const DIVISION: Record<string, 1 | 2 | 3 | 4> = { I: 1, II: 2, III: 3, IV: 4 }
export const toDivision = (p: { readonly tier: string | null; readonly rank: string | null }) =>
  ["CHALLENGER", "GRANDMASTER", "MASTER"].includes(p.tier ?? "MASTER") || p.rank === null ? undefined : DIVISION[p.rank]

/** A sortable rank: tier, then LP. */
export const rankScore = (p: ApiPlayer) =>
  (TIERS.length - TIERS.indexOf(toTier(p.tier))) * 100000 + (p.league_points ?? 0)

/** A row of the scouting table. */
export interface ScoutRow {
  readonly id: string
  readonly name: string
  readonly tag: string
  readonly role: Role | undefined
  readonly tier: Tier
  readonly division: 1 | 2 | 3 | 4 | undefined
  readonly lp: number
  readonly score: number
  readonly games: number
  readonly winrate: number
  readonly tracked: boolean
  /** On this browser's watchlist. */
  readonly watched: boolean
  readonly percentiles: ApiPlayer["percentiles"]
  /** The score of each rating, in the main role. */
  readonly ratings: Readonly<Record<string, number>>
  /** With the champion filter: the rating on that champion and the games on it. */
  readonly championRating: number | undefined
  readonly championGames: number | undefined
}

export const scoutRow = (p: ApiPlayer, watched = false): ScoutRow => ({
  id: p.puuid,
  ...splitId(p.riot_id),
  // With a champion filter the role is the one the champion was played most in.
  role: toRole(p.champion_role ?? p.main_role),
  tier: toTier(p.tier),
  division: toDivision(p),
  lp: p.league_points ?? 0,
  score: rankScore(p),
  games: p.games,
  winrate: p.winrate,
  tracked: p.tracked,
  watched,
  percentiles: p.percentiles,
  ratings: p.ratings ?? {},
  championRating: p.champion_rating,
  championGames: p.champion_games
})

// ---- Ratings -----------------------------------------------------------------------------------

/** The rating the screens use when they have to pick one: `overall` if there is one, else the first. */
export const defaultRating = (ratings: ReadonlyArray<ApiRatingInfo>) =>
  (ratings.find((r) => r.rating === "overall") ?? ratings[0])?.rating

/** The weights a rating gives to a role's metrics: its own table, else the common one. */
export const weightsFor = (info: ApiRatingInfo, role: string | null | undefined) =>
  info.weights?.roles[role ?? ""] ?? info.weights?.common ?? {}

/** One line of "what the rating is made of": a metric, its share of the weight, the player's percentile on it. */
export interface RatingPart {
  readonly metric: string
  readonly label: string
  /** The share of the rating's weight, 0 to 1. */
  readonly share: number
  readonly pct: number | null
}

/** The weighted metrics of a rating for a role, heaviest first, with the player's percentile on each. */
export const ratingParts = (
  info: ApiRatingInfo,
  role: string | null | undefined,
  catalog: ReadonlyArray<ApiMetric>,
  stats: ReadonlyArray<ApiMetricStat>
): ReadonlyArray<RatingPart> => {
  const weights = Object.entries(weightsFor(info, role)).filter(([, w]) => w > 0)
  const total = weights.reduce((n, [, w]) => n + w, 0)
  const pct = new Map(stats.map((s) => [s.metric, s.percentile]))
  return weights.map(([metric, w]): RatingPart => {
    const m = catalog.find((x) => x.metric === metric)
    return {
      metric,
      label: m === undefined ? metric : shortOf(m),
      share: total === 0 ? 0 : w / total,
      pct: pct.get(metric) ?? null
    }
  }).sort((a, b) => b.share - a.share || a.label.localeCompare(b.label))
}

/** The rating of a player on a champion (`""`: all champions). */
export const ratingOn = (ratings: ReadonlyArray<ApiRating> | undefined, name: string, champion: string) =>
  ratings?.find((r) => r.rating === name && (r.champion ?? "") === champion)

// ---- Values ------------------------------------------------------------------------------------

export const decimalsFor = (v: number) => (Math.abs(v) >= 100 ? 0 : Math.abs(v) >= 10 ? 1 : 2)
/** The raw value as shown: percentages are stored as ratios. */
export const scaled = (v: number, unit: string) => (unit === "%" ? v * 100 : v)
/** The unit as shown; an unknown unit (a club's own) stays raw. */
export const unitText = (unit: string) => {
  const key = `unit.${unit}`
  return hasKey(key) ? t(key) : unit === "" ? "" : ` ${unit}`
}
export const valueText = (v: number, unit: string) => {
  const x = scaled(v, unit)
  return `${num(x, decimalsFor(x))}${unitText(unit)}`
}

/** A percentile is shown only with enough games behind it. */
export const pctOf = (percentile: number | null, games: number) =>
  percentile !== null && games >= MIN_GAMES ? percentile : null

// ---- Metrics of a player -----------------------------------------------------------------------

/** A metric of the catalog with the player's figures in it (the stats of one role). */
export interface Entry {
  readonly m: ApiMetric
  readonly s: ApiMetricStat
  /** Null when the player has too few games. */
  readonly pct: number | null
  /** No good side: the percentile is shown without color and counts as neither strength nor weakness. */
  readonly neutral: boolean
}

/** The roles with enough games to be judged (the main role always), most played first. */
export const rolesOf = (roles: ReadonlyArray<{ readonly role: string; readonly games: number }>, main: string | null) =>
  roles.filter((r) => r.games >= MIN_GAMES || r.role === main)
    .sort((a, b) => (a.role === main ? -1 : b.role === main ? 1 : b.games - a.games)).flatMap((r) =>
      toRole(r.role) ?? []
    )

/** The stats joined to the catalog, in the order of the catalog. */
export const entriesOf = (
  catalog: ReadonlyArray<ApiMetric>,
  stats: ReadonlyArray<ApiMetricStat>
): ReadonlyArray<Entry> => {
  const byMetric = new Map(stats.map((s) => [s.metric, s]))
  return catalog.flatMap((m) => {
    const s = byMetric.get(m.metric)
    return s === undefined ? [] : [{ m, s, pct: pctOf(s.percentile, s.games), neutral: m.direction === "none" }]
  })
}

const categoryLabel = (c: string) => (CATEGORIES as ReadonlyArray<string>).includes(c) ? t(`cat.${c as Category}`) : c

const mean = (xs: ReadonlyArray<number>) => (xs.length === 0 ? null : xs.reduce((a, b) => a + b, 0) / xs.length)

/** The average percentile of each category (null when no metric has enough games). Neutral metrics do not count. */
export const categoryAverages = (es: ReadonlyArray<Entry>) =>
  CATEGORIES.map((c) => ({
    category: c,
    pct: mean(es.filter((e) => e.m.category === c && !e.neutral).flatMap((e) => e.pct ?? []))
  }))

/** The radar's data: one axis per category that has data (at least three are needed to draw a polygon). */
export const categorySeries = (name: string, es: ReadonlyArray<Entry>): Series => ({
  player: name,
  values: categoryAverages(es).map((c): Metric => ({
    metric: c.category,
    label: categoryLabel(c.category),
    value: c.pct,
    pct: c.pct,
    decimals: 0,
    min: 0,
    max: 100
  }))
})

/** One metric of a chart: the raw value as the catalog's unit wants it, the percentile, the neutral mark. */
export const metricOf = (e: Entry, group?: string): Metric => {
  const x = scaled(e.s.avg_value, e.m.unit)
  return {
    metric: e.m.metric,
    label: shortOf(e.m),
    full: e.m.label,
    value: x,
    pct: e.pct,
    unit: unitText(e.m.unit),
    decimals: decimalsFor(x),
    ...(group === undefined ? {} : { group }),
    ...(e.neutral ? { neutral: true } : {})
  }
}

/** The overview pizza: the flagship metrics, slices grouped and named by category. */
export const overviewSeries = (name: string, es: ReadonlyArray<Entry>): Series => ({
  player: name,
  values: CATEGORIES.flatMap((c) =>
    es.filter((e) => e.m.featured && e.m.category === c && e.pct !== null).map((e) => metricOf(e, categoryLabel(c)))
  )
})

/** The pizza of one category: all its metrics with a percentile. */
export const pizzaSeries = (name: string, es: ReadonlyArray<Entry>, category: string): Series => ({
  player: name,
  // More than this many slices and the labels collide: the flagship metrics first, the rest in the list below.
  values: es.filter((e) => e.m.category === category && e.pct !== null)
    .sort((a, b) => Number(b.m.featured) - Number(a.m.featured)).slice(0, PIZZA_SLICES)
    .sort((a, b) => es.indexOf(a) - es.indexOf(b)).map((e) => metricOf(e))
})

/** The most slices of a category pizza. */
const PIZZA_SLICES = 12

/** The metrics that count as strengths or weaknesses, best first. */
export const ranked = (es: ReadonlyArray<Entry>) =>
  es.flatMap((e) => (e.pct === null || e.neutral ? [] : [{ e, pct: e.pct }])).sort((a, b) => b.pct - a.pct)

/** The abbreviation of a metric, or its label. */
export const shortOf = (m: { readonly label: string; readonly short?: string }) => m.short ?? m.label

export { categoryLabel }
export type { ApiMetric }

export const spreadText = (sd: number, unit: string) => `±${valueText(Math.abs(sd), unit).replace(/^-/, "")}`

/** "2026-12-13 17:32:49.146" (UTC) as a date. */
export const parseUtc = (s: string) => new Date(`${s.replace(" ", "T")}Z`)
