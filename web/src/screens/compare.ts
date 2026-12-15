// Comparison: "which of the two?" Two headers, one radar, then the percentiles face to face.
// By default only the metrics where the two players are 20 points apart or more.
import { Subscription, UiSchema } from "@effect/ui"
import { Html } from "@effect/ui/html"
import { Schema } from "effect"
import type { ApiCategory, ApiMetric, ApiPlayerDetail, ApiRatingInfo, Catalog, ChampionNames } from "../data/api.ts"
import { player, swr } from "../data/api.ts"
import { categorySeries, defaultRating, entriesOf, type Entry, ratingOn } from "../data/derive.ts"
import { ApiError, errorText } from "../data/errors.ts"
import { num, t } from "../i18n/index.ts"
import {
  BIG_GAP,
  Button,
  type CompareGroup,
  CompareRows,
  EmptyState,
  ErrorState,
  Grid,
  Panel,
  RadarChart,
  RankCrest,
  RankLabel,
  RoleIcon,
  Section,
  Skeleton,
  StatTiles,
  Text
} from "../ui/index.ts"
import { profileOf, roleOf } from "./player.ts"
import { RatingTiles } from "./rating.ts"

const Msg = UiSchema.TaggedEnum({
  Loaded: { key: Schema.String, detail: Schema.Any },
  Failed: { error: ApiError },
  Retried: {},
  ChangedSide: { side: Schema.Literals(["a", "b"]) },
  ToggledAllMetrics: {}
})
type Msg = typeof Msg.Type

const side = (h: Html.H<Msg>, p: ReturnType<typeof profileOf>, which: "a" | "b", o: {
  readonly ratings: ReadonlyArray<ApiRatingInfo>
  readonly catalog: ReadonlyArray<ApiMetric>
  readonly championNames: ChampionNames
}) =>
  Panel(h, {
    children: [
      h.header.class("app-head compact").children(
        RankCrest(h, p.card.tier, { size: 48 }),
        h.div.class("app-head-main").children(
          h.h2.children(p.name, h.span.class("ui-player-tag").children(`#${p.tag}`)),
          h.div.class("app-head-meta").children(
            RoleIcon(h, p.role, { showLabel: true }),
            RankLabel(h, {
              tier: p.card.tier,
              ...(p.card.division === undefined ? {} : { division: p.card.division }),
              lp: p.card.lp
            })
          ),
          Text(h, { tone: "muted" }).children(
            t("player.record", { winrate: num(p.d.winrate * 100, 1), games: num(p.d.games) })
          )
        ),
        Button(h, { size: "sm", label: t("compare.change") }).on("click", Msg.ChangedSide({ side: which }))
      ),
      StatTiles(h).children(
        RatingTiles(h, {
          d: p.d,
          champion: "",
          ratings: o.ratings,
          catalog: o.catalog,
          key: which,
          championNames: o.championNames
        })
      )
    ]
  })

const gapOf = (a: number | null, b: number | null) => a !== null && b !== null ? Math.round(a) - Math.round(b) : null

const CompareScreen = (h: Html.H<Msg>, o: {
  readonly a: ApiPlayerDetail | undefined
  readonly b: ApiPlayerDetail | undefined
  readonly catalog: ReadonlyArray<ApiMetric>
  readonly categories: ReadonlyArray<ApiCategory>
  readonly ratings: ReadonlyArray<ApiRatingInfo>
  readonly showAll: boolean
  readonly championNames: ChampionNames
}) => {
  const { a, b } = o
  if (a === undefined || b === undefined) {
    return [
      Grid(h, { cols: 2 }).children(Skeleton(h, { block: true, height: 96 }), Skeleton(h, { block: true, height: 96 }))
    ]
  }
  const pa = profileOf(a, roleOf(a, ""))
  const pb = profileOf(b, roleOf(b, ""))
  const name = defaultRating(o.ratings)
  const ra = name === undefined ? undefined : ratingOn(a.ratings, name, "")
  const rb = name === undefined ? undefined : ratingOn(b.ratings, name, "")
  const diff = ra === undefined || rb === undefined ? 0 : Math.round(ra.score) - Math.round(rb.score)
  const ratingGap = ra === undefined || rb === undefined
    ? undefined
    : t("compare.rating", { gap: diff === 0 ? "0" : `${diff > 0 ? pa.name : pb.name} +${num(Math.abs(diff))}` })
  const nameA = `${pa.name}#${pa.tag}`
  const nameB = `${pb.name}#${pb.tag}`
  const esA = entriesOf(o.catalog, a.metrics)
  const esB = entriesOf(o.catalog, b.metrics)
  const pct = (es: ReadonlyArray<Entry>, key: string) => es.find((e) => e.m.metric === key)?.pct ?? null
  const all: ReadonlyArray<CompareGroup> = o.categories.flatMap((c) => {
    const rows = o.catalog.filter((m) => m.category === c.id)
      .map((m) => ({
        key: m.metric,
        label: m.label,
        a: pct(esA, m.metric),
        b: pct(esB, m.metric),
        ...(m.direction === "none" ? { neutral: true } : {})
      }))
      .filter((r) => r.a !== null || r.b !== null)
    return rows.length === 0 ? [] : [{ key: c.id, label: c.label, rows }]
  })
  const count = all.reduce((n, g) => n + g.rows.length, 0)
  const groups = o.showAll ? all : all.flatMap((g): ReadonlyArray<CompareGroup> => {
    const rows = g.rows.filter((r) => Math.abs(gapOf(r.a, r.b) ?? 0) >= BIG_GAP)
    return rows.length === 0 ? [] : [{ ...g, rows }]
  })
  const shown = groups.reduce((n, g) => n + g.rows.length, 0)
  return [
    Grid(h, { cols: 2 }).children(
      side(h, pa, "a", { ratings: o.ratings, catalog: o.catalog, championNames: o.championNames }),
      side(h, pb, "b", { ratings: o.ratings, catalog: o.catalog, championNames: o.championNames })
    ),
    ratingGap === undefined ? false : Text(h, { tone: "muted" }).children(ratingGap),
    Section(h, {
      id: "radar",
      title: t("compare.profile"),
      children: [
        h.div.class("app-radar").children(
          RadarChart(h, {
            key: "radar-cmp",
            series: [categorySeries(nameA, esA, o.categories), categorySeries(nameB, esB, o.categories)]
          })
        )
      ]
    }),
    Section(h, {
      id: "metrics",
      title: t("compare.metrics"),
      ...(o.showAll ? {} : { text: t("compare.metrics.big", { n: num(shown), total: num(count) }) }),
      children: [
        shown === 0
          ? EmptyState(h, { icon: "compare", title: t("compare.none.title"), text: t("compare.none.text") })
          : CompareRows(h, { label: t("compare.metrics"), a: nameA, b: nameB, gap: t("compare.gap"), groups }),
        Button(h, { label: o.showAll ? t("compare.showBig") : t("compare.showAll") }).on(
          "click",
          Msg.ToggledAllMetrics()
        )
      ]
    })
  ]
}

// ---- The component -------------------------------------------------------------------------------

const Events = UiSchema.TaggedEnum({
  /** Asks for another player on one side (the command palette). */
  ChangedSide: { side: Schema.Literals(["a", "b"]) },
  /** A compared player's Riot ID, once loaded (the breadcrumb). */
  Named: { puuid: Schema.String, riotId: Schema.String },
  /** Left its first state: opening it again starts afresh. */
  Touched: {}
})

const Props = Schema.Struct({
  a: Schema.String,
  b: Schema.String,
  period: Schema.String,
  /** On screen: it loads only then. */
  active: Schema.Boolean,
  catalog: Schema.Any,
  ratings: Schema.Any,
  championNames: Schema.Any
})
type Props = {
  readonly a: string
  readonly b: string
  readonly period: string
  readonly active: boolean
  readonly catalog: Catalog | null
  readonly ratings: ReadonlyArray<ApiRatingInfo>
  readonly championNames: ChampionNames
}

/** Each side is the player's sheet in the main role, all champions. */
const sheet = (puuid: string, period: string) => player(puuid, { period, role: "", champion: "" })
const keyOf = (puuid: string, period: string) => `${puuid}|${period}`

const Model = Schema.Struct({
  showAll: Schema.Boolean,
  /** The sheets loaded, by `keyOf`: a side keeps its last one while the next loads. */
  details: Schema.Record(Schema.String, Schema.Any),
  error: Schema.NullOr(ApiError),
  attempt: Schema.Number
})

const sideOf = (details: Readonly<Record<string, unknown>>, puuid: string, period: string) =>
  (details[keyOf(puuid, period)] as ApiPlayerDetail | undefined) ?? sheet(puuid, period).peek()

const compareView = (
  h: Html.H<Msg>,
  a: ApiPlayerDetail | undefined,
  b: ApiPlayerDetail | undefined,
  catalog: Catalog,
  ratings: ReadonlyArray<ApiRatingInfo>,
  showAll: boolean,
  championNames: ChampionNames
) =>
  h.div.class("app-page compare").children(
    CompareScreen(h, {
      a,
      b,
      catalog: catalog.metrics,
      categories: catalog.categories,
      ratings,
      showAll,
      championNames
    }) as never
  )

export const ComparePage = Html.component({
  name: "Compare",
  props: Props,
  model: Model,
  message: Msg,
  events: Events,
  restore: false
}).make({
  init: () => ({ showAll: false, details: {}, error: null, attempt: 0 }),
  update: ($, msg) => {
    const m = $.model
    switch (msg._tag) {
      case "Loaded":
        return m.details[msg.key] === msg.detail
          ? m
          : $.set({ ...m, details: { ...m.details, [msg.key]: msg.detail }, error: null }).emit(
            Events.Named({
              puuid: (msg.detail as ApiPlayerDetail).puuid,
              riotId: (msg.detail as ApiPlayerDetail).riot_id
            })
          )
      case "Failed":
        return $.set({ ...m, error: msg.error })
      case "Retried":
        return $.set({ ...m, error: null, attempt: m.attempt + 1 })
      case "ChangedSide":
        return $.emit(Events.ChangedSide({ side: msg.side }))
      case "ToggledAllMetrics":
        return $.set({ ...m, showAll: !m.showAll }).emit(Events.Touched())
    }
  },
  subscriptions: ({ model, props }) => {
    const p = props as Props
    if (!p.active) return []
    const side = (lane: "a" | "b", puuid: string) => {
      const key = keyOf(puuid, p.period)
      return Subscription.make(
        lane,
        [key, model.attempt],
        () => swr(sheet(puuid, p.period), (detail) => Msg.Loaded({ key, detail }), (error) => Msg.Failed({ error }))
      )
    }
    return [side("a", p.a), side("b", p.b)]
  },
  view: (h, m) => {
    const p = h.props as Props
    if (m.error !== null) {
      return h.div.class("app-page error").children(
        ErrorState(h, { message: errorText(m.error), onRetry: Msg.Retried() })
      )
    }
    return p.catalog === null
      ? h.div.class("app-page compare").children(Skeleton(h, { lines: 6 }))
      : h.lazy(
        compareView,
        sideOf(m.details, p.a, p.period),
        sideOf(m.details, p.b, p.period),
        p.catalog,
        p.ratings,
        m.showAll,
        p.championNames
      )
  }
})
