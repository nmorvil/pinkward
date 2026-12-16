// A sorted list of horizontal percentile bars: an example chart built from primitives only.
import type { Html } from "@effect/ui/html"
import { num, t } from "../i18n/index.ts"
import {
  AxisX,
  band,
  Bar,
  byPct,
  Chart,
  ChartFigure,
  fmtValue,
  type HoverApi,
  linear,
  noHover,
  type Place,
  type Series,
  textSize,
  type Tip,
  tok,
  Txt
} from "./chart/index.ts"

const geo = (s: Series) => {
  const W = tok("--chart-bars-w")
  const label = W * 0.3
  const rows = byPct(s.values)
  const H = rows.length * tok("--chart-bars-row") + textSize() * 4
  const y = band(rows.map((m) => m.metric), [0, H - textSize() * 4])
  return { W, H, label, rows, y, x: linear([0, 100], [label, W - tok("--chart-pad") * 1.6]) }
}

export const barsSvg = <M>(h: Html.H<M>, s: Series, hover: HoverApi = noHover, place?: Place) => {
  const g = geo(s)
  return Chart(h, {
    width: g.W,
    height: g.H,
    hover,
    ...(place === undefined ? {} : { place }),
    label: t("chart.titled", {
      title: s.player,
      text: g.rows.map((m) => t("chart.metric", { label: m.label, pct: num(Math.round(m.pct ?? 0)) })).join(", ")
    }),
    children: [
      AxisX(h, { scale: g.x, y: g.H - textSize() * 3, gridTop: 0, count: 4 }),
      g.rows.map((m, i) =>
        hover.bind(h.el("g").key(m.metric), i).children(
          Txt(h, {
            x: g.label - tok("--chart-label-gap"),
            y: g.y(m.metric) + g.y.size / 2,
            anchor: "end",
            className: "strong",
            children: m.label
          }),
          Bar(h, { x: g.x(0), y: g.y(m.metric), width: g.x(100) - g.x(0), height: g.y.size, className: "track" }),
          Bar(h, {
            x: g.x(0),
            y: g.y(m.metric),
            width: g.x(m.pct ?? 0) - g.x(0),
            height: g.y.size,
            tone: m.neutral === true ? "none" : m.pct,
            ...(hover.active === i ? { className: "on" } : {})
          }),
          Txt(h, {
            x: g.x(100) + tok("--chart-label-gap"),
            y: g.y(m.metric) + g.y.size / 2,
            className: "value",
            tone: m.neutral === true ? "none" : m.pct,
            children: num(Math.round(m.pct ?? 0))
          })
        )
      )
    ]
  })
}

export const PercentileBars = <M>(
  h: Html.H<M>,
  o: { readonly series: Series; readonly key?: string; readonly caption?: string }
) => {
  const g = geo(o.series)
  const tip = (i: number): Tip => {
    const m = g.rows[i]!
    return { x: g.x(m.pct ?? 0), y: g.y(m.metric), title: m.label, lines: [fmtValue(m)], pct: m.pct }
  }
  return ChartFigure(h, {
    ...(o.key === undefined ? {} : { key: o.key }),
    width: g.W,
    height: g.H,
    draw: (hh, hover) => barsSvg(hh, o.series, hover),
    tip,
    ...(o.caption === undefined ? {} : { caption: o.caption })
  })
}
