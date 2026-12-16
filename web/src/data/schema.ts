// The API's answers as Schemas, decoded once where they arrive (`api.ts`); the types the screens use derive from them.
// Field names are the server's JSON (`src/serve.rs`, described in `docs/ARCHITECTURE.md`).
import { Schema, SchemaGetter } from "effect"

const Num = Schema.Number
const Str = Schema.String
const opt = Schema.optionalKey
const Scores = Schema.Record(Str, Num)

/** The texts a catalog entry has in another language. */
export const Localized = Schema.Struct({ label: opt(Str), short: opt(Str), description: opt(Str) })
export type Localized = typeof Localized.Type
const Translations = Schema.Record(Str, Localized)

export const ApiPlayer = Schema.Struct({
  puuid: Str,
  /** "Name#TAG". */
  riot_id: Str,
  /** TOP, JUNGLE, MIDDLE, BOTTOM or UTILITY. */
  main_role: Schema.NullOr(Str),
  tier: Schema.NullOr(Str),
  /** I to IV. */
  rank: Schema.NullOr(Str),
  league_points: Schema.NullOr(Num),
  games: Num,
  /** 0 to 1. */
  winrate: Num,
  /** A player of `[collect] players`. */
  tracked: Schema.Boolean,
  /** The percentile (0 to 100) of each metric with enough games, in the main role over the period. */
  percentiles: Scores,
  /** The score (0 to 100) of each rating in the main role, all champions. Absent on servers without ratings. */
  ratings: opt(Scores),
  /** With the `champion` filter: the rating on that champion, the games on it and the role it was played most in. */
  champion_rating: opt(Num),
  champion_games: opt(Num),
  champion_role: opt(Str)
})
export type ApiPlayer = typeof ApiPlayer.Type

export const PlayersPage = Schema.Struct({ total: Num, players: Schema.Array(ApiPlayer) })
export type PlayersPage = typeof PlayersPage.Type

export const ApiMetric = Schema.Struct({
  metric: Str,
  label: Str,
  /** The abbreviation for tight places ("GD@15"); `label` when absent. */
  short: opt(Str),
  description: Str,
  /** The texts in the other languages, by language tag; `label` and co. are the default. */
  i18n: opt(Translations),
  unit: Str,
  category: Str,
  grain: Schema.Literals(["match", "player"]),
  /** `none`: no good side (its percentile is a position, not a grade). */
  direction: Schema.Literals(["higher", "lower", "none"]),
  /** One of the flagship metrics: the "Overview" columns and the overview pizza. */
  featured: Schema.Boolean
})
export type ApiMetric = typeof ApiMetric.Type

/** A metric category (`metrics/categories.toml`), in display order. */
export const ApiCategory = Schema.Struct({ id: Str, label: Str, i18n: opt(Translations) })
export type ApiCategory = typeof ApiCategory.Type

/** The metric catalog and its categories (in display order), in the interface language. */
export const Catalog = Schema.Struct({ metrics: Schema.Array(ApiMetric), categories: Schema.Array(ApiCategory) })
export type Catalog = typeof Catalog.Type

/** A metric of a player, in one role. The label, unit and category are in the catalog. */
export const ApiMetricStat = Schema.Struct({
  metric: Str,
  role: Str,
  games: Num,
  avg_value: Num,
  /** Null for profile metrics (one value per player, no per-game spread). */
  stddev: Schema.NullOr(Num),
  /** 0 to 100, the direction of the metric is already applied (`none`: the plain position). */
  percentile: Schema.NullOr(Num),
  reference_players: Num,
  /** The window the figures come from: the longest period for profile metrics, whatever was asked. */
  period_days: opt(Num)
})
export type ApiMetricStat = typeof ApiMetricStat.Type

/** A rating of a player: `champion` null is all champions together. */
export const ApiRating = Schema.Struct({
  rating: Str,
  champion: Schema.NullOr(Str),
  games: Num,
  /** 0 to 100. */
  score: Num,
  /** The share of the rating's weight that had data. */
  coverage: Num
})
export type ApiRating = typeof ApiRating.Type

/** `GET /api/ratings`. */
export const ApiRatingInfo = Schema.Struct({
  rating: Str,
  label: Str,
  description: Str,
  i18n: opt(Translations),
  /** The weights of the rating's metrics: `common`, and a complete table for each role that has its own. */
  weights: Schema.Struct({ common: Scores, roles: Schema.Record(Str, Scores) })
})
export type ApiRatingInfo = typeof ApiRatingInfo.Type

/** `GET /api/champions`: a champion played in the period (and role). */
export const ApiChampionPlayed = Schema.Struct({
  champion_id: Num,
  /** Riot's name ("MonkeyKing"): what the `champion` filter takes. */
  champion_name: Str,
  games: Num
})
export type ApiChampionPlayed = typeof ApiChampionPlayed.Type

/** A champion of Community Dragon's summary (`id` -1 is "None"). */
export const ChampionSummary = Schema.Struct({ id: Num, name: Str, alias: Str })

/** One champion of `champion_metrics`: the percentile of the flagship match metrics on that champion. */
export const ApiChampionMetrics = Schema.Struct({ champion: Str, games: Num, metrics: Scores })
export type ApiChampionMetrics = typeof ApiChampionMetrics.Type

export const ApiGame = Schema.Struct({
  match_id: Str,
  /** "2026-12-13 17:32:49.146", UTC. */
  game_start: Str,
  champion_name: Str,
  champion_id: Num,
  role: Str,
  kills: Num,
  deaths: Num,
  assists: Num,
  win: Schema.Boolean,
  /** LP won or lost, when the rank history tells it for sure; absent otherwise. */
  lp_delta: opt(Schema.NullOr(Num))
})
export type ApiGame = typeof ApiGame.Type

/** The API sends a null win rate with no game in the period: the sheet shows 0. */
const WinRate = Schema.NullOr(Num).pipe(
  Schema.decodeTo(Num, { decode: SchemaGetter.transform((n) => n ?? 0), encode: SchemaGetter.transform((n) => n) })
)

export const ApiPlayerDetail = Schema.Struct({
  puuid: Str,
  riot_id: Str,
  main_role: Schema.NullOr(Str),
  tier: Schema.NullOr(Str),
  rank: Schema.NullOr(Str),
  league_points: Schema.NullOr(Num),
  games: Num,
  /** 0 to 1. */
  winrate: WinRate,
  /** The period, the role and the champion the sheet answers for. */
  period_days: opt(Num),
  role: opt(Schema.NullOr(Str)),
  champion: opt(Schema.NullOr(Str)),
  /** The roles the player has games in. */
  roles: Schema.Array(Schema.Struct({ role: Str, games: Num })),
  /** The champions of the filter. */
  champions: Schema.Array(Schema.Struct({ champion_name: Str, champion_id: Num, games: Num })),
  metrics: Schema.Array(ApiMetricStat),
  /** Absent until the API computes ratings. */
  ratings: opt(Schema.Array(ApiRating)),
  /** Every champion of the role with enough games, most played first (empty with a champion filter). */
  champion_metrics: opt(Schema.Array(ApiChampionMetrics)),
  recent_games: Schema.Array(ApiGame)
})
export type ApiPlayerDetail = typeof ApiPlayerDetail.Type

export const ApiChampion = Schema.Struct({
  champion_id: Num,
  champion_name: Str,
  games: Num,
  winrate: Num,
  kills: Num,
  deaths: Num,
  assists: Num,
  kda: Num
})
export type ApiChampion = typeof ApiChampion.Type

export const ApiDuo = Schema.Struct({ puuid: Str, riot_id: Str, games: Num, winrate: Num })
export type ApiDuo = typeof ApiDuo.Type

export const ApiRankPoint = Schema.Struct({
  /** When the state started (first reading showing it): "2026-12-13 18:47:01.008", UTC. */
  collected_at: Str,
  /** The last reading that showed it, UTC. */
  seen_until: Str,
  queue_type: Str,
  tier: Str,
  rank: Str,
  league_points: Num,
  /** One continuous scale: 400 per tier and 100 per division up to Diamond, then LP above Master 0 (2800). */
  ladder: Num,
  wins: Num,
  losses: Num
})
export type ApiRankPoint = typeof ApiRankPoint.Type

/** What goes with a player whatever the role and the champion: the pool, the duos, the LP curve. */
export const PlayerContext = Schema.Struct({
  champions: Schema.Array(ApiChampion),
  duos: Schema.Array(ApiDuo),
  rankHistory: Schema.Array(ApiRankPoint)
})
export type PlayerContext = typeof PlayerContext.Type
