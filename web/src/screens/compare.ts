// Comparison: "which of the two?" Two headers, one radar, then the percentiles face to face.
// By default only the metrics where the two players are 20 points apart or more.
import type { Html } from "@effect/ui/html"
import type { ApiCategory, ApiMetric, ApiPlayerDetail, ApiRatingInfo, ChampionNames } from "../data/api.ts"
import { categorySeries, defaultRating, entriesOf, type Entry, ratingOn } from "../data/derive.ts"
import { num, t } from "../i18n/index.ts"
import {
  BIG_GAP,
  Button,
  type CompareGroup,
  CompareRows,
  EmptyState,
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
import { type AppMsg, M } from "./msg.ts"
import { profileOf, roleOf } from "./player.ts"
import { RatingTiles } from "./rating.ts"

const side = (h: Html.H<AppMsg>, p: ReturnType<typeof profileOf>, which: "a" | "b", o: {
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
        Button(h, { size: "sm", label: t("compare.change") }).on("click", M.OpenedPalette({ mode: which }))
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

export const CompareScreen = (h: Html.H<AppMsg>, o: {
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
        Button(h, { label: o.showAll ? t("compare.showBig") : t("compare.showAll") }).on("click", M.ToggledAllMetrics())
      ]
    })
  ]
}
