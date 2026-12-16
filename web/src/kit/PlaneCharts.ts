// Showcase of the two-dimensional charts: scatter, map (points and density), heatmaps, and their share cards.
import type { Html } from "@effect/ui/html"
import { num, t } from "../i18n/index.ts"
import {
  ContextFooter,
  DensityLayer,
  ExportPngButton,
  Heatmap,
  MapChart,
  type MapPoint,
  mapSvg,
  type Mark,
  noHover,
  pctClass,
  PlayerHeader,
  PointsLayer,
  rampClass,
  type Role,
  roleLabel,
  Row,
  ScatterChart,
  scatterSvg,
  Section,
  Seg,
  ShareCard,
  Stack
} from "../ui/index.ts"
import { cardPlayer } from "./charts.ts"
import type { Player } from "./data.ts"
import { deathPositions, minuteGrid, roleMetricGrid, scatterPoints } from "./planeData.ts"

/** A custom mark in 10 lines: a cross for a death. */
const DeathMark: Mark<MapPoint> = (h, at, _datum, s) =>
  h.el("g").children(
    Seg(h, { x1: at.x - s.size, y1: at.y - s.size, x2: at.x + s.size, y2: at.y + s.size, className: "cross" }),
    Seg(h, { x1: at.x - s.size, y1: at.y + s.size, x2: at.x + s.size, y2: at.y - s.size, className: "cross" })
  )

const ROLES: ReadonlyArray<Role> = ["TOP", "JUNGLE", "MID", "BOT", "SUPPORT"]
const METRICS = [0, 1, 2, 4, 5, 7] as const
const metricLabel = (i: number) => t(`kit2.metric.${i}` as "kit2.metric.0")

export const chartsTwoD = <M>(
  h: Html.H<M>,
  ctx: {
    readonly a: Player
    readonly c: Player
    readonly players: ReadonlyArray<Player>
    readonly mids: ReadonlyArray<Player>
  }
) => {
  const { a, c } = ctx
  const refs = ctx.mids.slice(0, 67)
  const points = scatterPoints(refs, [refs[3]!.id, refs[17]!.id, refs[29]!.id, refs[41]!.id, refs[52]!.id])
  const scatter = {
    points,
    title: t("kit2.scatter.chartTitle"),
    x: { label: t("kit2.scatter.x"), unit: "", decimals: 0 },
    y: { label: t("kit2.scatter.y"), unit: t("kit2.unit.percent"), decimals: 0 },
    quadrants: {
      tl: t("kit2.scatter.tl"),
      tr: t("kit2.scatter.tr"),
      bl: t("kit2.scatter.bl"),
      br: t("kit2.scatter.br")
    },
    trend: true
  }
  const deaths = deathPositions(180)
  const minutes = [5, 10, 15, 20, 25]
  return [
    Section(h, {
      id: "scatter",
      title: t("kit2.scatter.title"),
      text: t("kit2.scatter.text"),
      children: [
        Row(h, { gap: "lg", align: "start" }).children(
          h.div.class("kit-w560").children(
            ScatterChart(h, { key: "scatter", options: scatter, caption: t("kit2.scatter.caption") })
          ),
          h.div.class("kit-w560").children(
            ScatterChart(h, {
              key: "scatter-b",
              options: { ...scatter, quadrants: {}, trend: false },
              caption: t("kit2.scatter.captionPlain")
            })
          )
        )
      ]
    }),
    Section(h, {
      id: "map",
      title: t("kit2.map.title"),
      text: t("kit2.map.text"),
      children: [
        Row(h, { gap: "lg", align: "start" }).children(
          h.div.class("kit-w560").children(
            MapChart(h, {
              key: "map-points",
              layers: [PointsLayer(deaths, { mark: DeathMark })],
              title: t("kit2.map.deaths"),
              caption: t("kit2.map.captionPoints")
            })
          ),
          h.div.class("kit-w560").children(
            MapChart(h, {
              key: "map-density",
              layers: [DensityLayer(deaths)],
              title: t("kit2.map.deaths"),
              caption: t("kit2.map.captionDensity")
            })
          ),
          h.div.class("kit-w560").children(
            MapChart(h, {
              key: "map-both",
              layers: [DensityLayer(deaths), PointsLayer(deaths)],
              title: t("kit2.map.deaths"),
              caption: t("kit2.map.captionBoth")
            })
          )
        )
      ]
    }),
    Section(h, {
      id: "heatmap",
      title: t("kit2.heat.title"),
      text: t("kit2.heat.text"),
      children: [
        Row(h, { gap: "lg", align: "start" }).children(
          h.div.class("kit-w560").children(
            Heatmap(h, {
              key: "heat-role",
              title: t("kit2.heat.byRole"),
              rows: ROLES.map((r) => roleLabel(r)),
              cols: METRICS.map(metricLabel),
              values: roleMetricGrid(ctx.players, ROLES, METRICS),
              colorOf: pctClass,
              format: (v) => num(v),
              caption: t("kit2.heat.byRole")
            })
          ),
          h.div.class("kit-w560").children(
            Heatmap(h, {
              key: "heat-minute",
              title: t("kit2.heat.byMinute"),
              rows: minutes.map((m) => t("kit2.minute", { n: m })),
              cols: METRICS.map(metricLabel),
              values: minuteGrid(a, minutes.length, METRICS),
              colorOf: pctClass,
              format: (v) => num(v),
              caption: t("kit2.heat.byMinute")
            })
          ),
          h.div.class("kit-w560").children(
            Heatmap(h, {
              key: "heat-density",
              title: t("kit2.heat.density"),
              rows: minutes.map((m) => t("kit2.minute", { n: m })),
              cols: ROLES.map((r) => roleLabel(r)),
              values: minutes.map((_, mi) => ROLES.map((_r, ri) => ((mi + 1) * (ri + 2)) % 9)),
              colorOf: (v) => rampClass(v, 8),
              caption: t("kit2.heat.density")
            })
          )
        )
      ]
    }),
    Section(h, {
      id: "chart-cards",
      title: t("kit2.cards.title"),
      text: t("kit2.cards.text"),
      children: [
        Row(h, { gap: "lg", align: "start" }).children(
          Stack(h).children(
            h.div.class("kit-card").children(
              ShareCard(h, {
                id: "card-scatter",
                format: "square",
                label: t("kit2.cards.scatter"),
                header: PlayerHeader(cardPlayer(a)),
                footer: ContextFooter(t("kit2.cards.scatterContext")),
                body: (box) => scatterSvg(h, scatter, noHover, box)
              })
            ),
            ExportPngButton(h, {
              key: "exp-scatter",
              props: { target: "card-scatter", filename: "pinkward-scatter-1080.png" }
            })
          ),
          Stack(h).children(
            h.div.class("kit-card").children(
              ShareCard(h, {
                id: "card-map",
                format: "square",
                label: t("kit2.cards.map"),
                header: PlayerHeader(cardPlayer(c)),
                footer: ContextFooter(t("kit2.cards.mapContext")),
                body: (box) =>
                  mapSvg(
                    h,
                    {
                      layers: [DensityLayer(deaths), PointsLayer(deaths, { mark: DeathMark })],
                      title: t("kit2.map.deaths")
                    },
                    noHover,
                    box
                  )
              })
            ),
            ExportPngButton(h, { key: "exp-map", props: { target: "card-map", filename: "pinkward-map-1080.png" } })
          )
        )
      ]
    })
  ]
}
