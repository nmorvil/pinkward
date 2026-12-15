// The numbers: an indicator (`Stat`), a trend (`Sparkline`) and a player's position among the
// reference players (`Distribution`). Sparkline and Distribution are assemblies of chart primitives.
import type { View } from "@effect/ui"
import type { Html } from "@effect/ui/html"
import {
  AxisX,
  Chart,
  Dot,
  fmtNum,
  Line,
  type Linear,
  linear,
  pctTone,
  Seg,
  textSize,
  tok,
  Txt
} from "./chart/index.ts"
import { Icon } from "./Icon.ts"
import "./Data.css"
import { num, t } from "../i18n/index.ts"

/** A key figure, its label and its change (in points). */
export const Stat = <M>(
  h: Html.H<M>,
  o: {
    readonly label: string
    readonly value: string
    readonly unit?: string
    readonly delta?: number
    readonly deltaDecimals?: number
    readonly deltaLabel?: string
    readonly spark?: ReadonlyArray<number>
  }
) =>
  h.div.class("ui-stat").children(
    h.span.class("ui-stat-label").children(o.label),
    h.div.class("ui-stat-row").children(
      h.span.class("ui-stat-value mono").children(o.value, o.unit !== undefined && h.small.children(o.unit)),
      o.spark !== undefined && Sparkline(h, { values: o.spark, label: t("chart.trend", { label: o.label }) })
    ),
    o.delta !== undefined && h.span.class("ui-stat-delta").children(
      Icon(h, o.delta >= 0 ? "arrow-up" : "arrow-down", { size: 12 }),
      h.span.class("mono").children(`${o.delta >= 0 ? "+" : ""}${fmtNum(o.delta, o.deltaDecimals ?? 1)}`),
      o.deltaLabel !== undefined && h.span.class("ui-stat-delta-label").children(o.deltaLabel)
    )
  )

/** A compact key figure: label, value, a small note. `pct` colors the value with the percentile scale. */
export const StatTile = <M, C extends View.Children<M> = readonly []>(
  h: Html.H<M>,
  o: {
    readonly key?: string
    readonly label: string
    readonly value: string
    readonly note?: string
    readonly pct?: number
    /** A short text shown on hover (a native tooltip). */
    readonly title?: string
    /** What opens under the tile on hover, on focus and on touch (a composition: `RatingBreakdown`...). */
    readonly pop?: C
  }
) =>
  h.div.key(o.key ?? o.label).class(
    `ui-tile${o.pct === undefined ? "" : ` tone-${pctTone(o.pct)}`}${o.pop === undefined ? "" : " has-pop"}`
  )
    .attr("title", o.pop === undefined ? o.title : undefined)
    .attr("tabindex", o.pop === undefined ? undefined : "0")
    .children(
      h.span.class("ui-tile-label").children(o.label),
      h.span.class("ui-tile-value mono").children(o.value),
      o.note !== undefined && h.span.class("ui-tile-note").children(o.note),
      o.pop !== undefined && h.div.class("ui-pop ui-tile-pop").attr("role", "tooltip").children(o.pop)
    )

/** A row of `StatTile`s that share the width. */
export const StatTiles = <M>(h: Html.H<M>) => h.div.class("ui-tiles")

/** A trend line and its last point. Size from `--chart-spark-w` and `--chart-spark-h` (or `width`, `height`). */
export const Sparkline = <M>(
  h: Html.H<M>,
  o: {
    readonly values: ReadonlyArray<number>
    readonly label: string
    readonly width?: number
    readonly height?: number
  }
) => {
  const w = o.width ?? tok("--chart-spark-w")
  const ht = o.height ?? tok("--chart-spark-h")
  const pad = tok("--chart-dot-r")
  const x = linear([0, Math.max(1, o.values.length - 1)], [pad, w - pad])
  const lo = Math.min(...o.values)
  const hi = Math.max(...o.values)
  // A flat series sits in the middle instead of dividing by zero.
  const y = linear(lo === hi ? [lo - 1, hi + 1] : [lo, hi], [ht - pad, pad])
  const pts = o.values.map((v, i) => [x(i), y(v)] as const)
  const last = pts[pts.length - 1]
  return Chart(h, {
    width: w,
    height: ht,
    label: o.label,
    className: "spark",
    children: [Line(h, { points: pts }), last !== undefined && Dot(h, { x: last[0], y: last[1], className: "me" })]
  })
}

const stack = (xs: ReadonlyArray<number>, scale: Linear, size: number) => {
  const bins = new Map<number, number>()
  return xs.map((v) => {
    const bin = Math.round(scale(v) / size)
    const level = bins.get(bin) ?? 0
    bins.set(bin, level + 1)
    return level
  })
}

/** A band of points (the reference players) and the player's position, in the color of their percentile. */
export const Distribution = <M>(
  h: Html.H<M>,
  o: {
    readonly label: string
    readonly reference: ReadonlyArray<number>
    readonly value: number
    readonly unit?: string
    readonly decimals?: number
  }
) => {
  const W = tok("--chart-w-narrow")
  const pad = tok("--chart-pad")
  const r = tok("--chart-dot-r") / 1.5
  const all = [...o.reference, o.value]
  const x = linear([Math.min(...all), Math.max(...all)], [pad, W - pad])
  const below = o.reference.filter((v) => v < o.value).length
  const rank = o.reference.length === 0 ? 0 : (below / o.reference.length) * 100
  const levels = stack(o.reference, x, r * 3)
  const axisY = Math.min(8, Math.max(...levels, 0) + 2) * r * 2.4 + textSize() * 2
  return h.div.class(`ui-dist tone-${pctTone(rank)}`).children(
    Chart(h, {
      width: W,
      height: axisY + textSize() * 3,
      label: t("chart.distribution", {
        label: o.label,
        value: fmtNum(o.value, o.decimals ?? 1),
        pct: num(Math.round(rank)),
        n: num(o.reference.length)
      }),
      children: [
        o.reference.map((v, i) =>
          Dot(h, { x: x(v), y: axisY - r * 2.4 * (1 + Math.min(levels[i]!, 8)), radius: r, className: "muted" }).key(
            `d${i}`
          )
        ),
        Seg(h, { x1: x(o.value), x2: x(o.value), y1: textSize(), y2: axisY, className: "dashed" }),
        Dot(h, { x: x(o.value), y: textSize(), size: "hi", tone: rank, className: "me" }),
        AxisX(h, { scale: x, y: axisY, ...(o.unit === undefined ? {} : { unit: o.unit }), decimals: o.decimals ?? 1 }),
        Txt(h, {
          x: x(o.value) + tok("--chart-dot-r-hi") * 2,
          y: textSize(),
          className: "value",
          tone: rank,
          children: fmtNum(o.value, o.decimals ?? 1)
        })
      ]
    }),
    h.p.class("ui-dist-note").children(
      t("chart.distribution.note", { n: num(o.reference.length), pct: num(Math.round(rank)) })
    )
  )
}
