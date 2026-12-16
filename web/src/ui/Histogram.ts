// A metric's histogram with the player's position: a second example built from primitives only.
import type { Html } from "@effect/ui/html"
import { num, plural, t } from "../i18n/index.ts"
import {
  AxisX,
  Bar,
  Chart,
  ChartFigure,
  fmtNum,
  histogram,
  type HoverApi,
  linear,
  noHover,
  Seg,
  textSize,
  type Tip,
  tok,
  Txt
} from "./chart/index.ts"

export interface HistogramOptions {
  readonly values: ArrayLike<number>
  readonly title: string
  /** The player: their value and name. */
  readonly me?: { readonly value: number; readonly label: string }
  readonly unit?: string
  readonly bins?: number
  /** A fixed value range (percentiles: 0 to 100); otherwise the values' extent. */
  readonly domain?: readonly [number, number]
}

const extentOf = (values: ArrayLike<number>, extra?: number): readonly [number, number] => {
  let lo = extra === undefined ? Infinity : extra
  let hi = extra === undefined ? -Infinity : extra
  for (let i = 0; i < values.length; i++) {
    const v = values[i]!
    if (v < lo) lo = v
    if (v > hi) hi = v
  }
  return Number.isFinite(lo) && Number.isFinite(hi) ? [lo, hi] : [0, 1]
}

const geo = (o: HistogramOptions) => {
  const W = tok("--chart-w-narrow")
  const H = tok("--chart-hist-h")
  const domain = o.domain ?? extentOf(o.values, o.me?.value)
  const bins = histogram(o.values, domain, o.bins ?? 14)
  const x = linear([bins[0]!.from, bins[bins.length - 1]!.to], [tok("--chart-pad"), W - tok("--chart-pad")])
  const baseY = H - textSize() * 4
  const top = Math.max(1, ...bins.map((b) => b.count))
  return { W, H, bins, x, baseY, y: linear([0, top], [baseY, textSize() * 3]) }
}

export const histogramSvg = <M>(h: Html.H<M>, o: HistogramOptions, hover: HoverApi = noHover) => {
  const g = geo(o)
  const mine = o.me === undefined ? -1 : g.bins.findIndex((b) => o.me!.value >= b.from && o.me!.value <= b.to)
  return Chart(h, {
    width: g.W,
    height: g.H,
    hover,
    className: "histogram",
    label: o.me === undefined
      ? t("chart.histogram", { title: o.title, n: num(o.values.length) })
      : t("chart.histogram.me", {
        title: o.title,
        n: num(o.values.length),
        me: `${o.me.label} ${fmtNum(o.me.value)}`
      }),
    children: [
      g.bins.map((b, i) =>
        hover.bind(
          Bar(h, {
            x: g.x(b.from) + 1,
            y: g.y(b.count),
            width: g.x(b.to) - g.x(b.from) - 2,
            height: g.baseY - g.y(b.count),
            className: i === mine ? "hi" : "muted"
          }).key(`b${i}`),
          i
        )
      ),
      AxisX(h, { scale: g.x, y: g.baseY, ...(o.unit === undefined ? {} : { unit: o.unit }) }),
      o.me !== undefined &&
      [
        Seg(h, { x1: g.x(o.me.value), x2: g.x(o.me.value), y1: textSize() * 2, y2: g.baseY, className: "dashed" }),
        Txt(h, {
          x: g.x(o.me.value),
          y: textSize(),
          anchor: "middle",
          className: "strong",
          children: `${o.me.label} ${fmtNum(o.me.value)}`
        })
      ]
    ]
  })
}

export const Histogram = <M>(
  h: Html.H<M>,
  o: HistogramOptions & { readonly key?: string; readonly caption?: string }
) => {
  const g = geo(o)
  const tip = (i: number): Tip => {
    const b = g.bins[i]!
    return {
      x: (g.x(b.from) + g.x(b.to)) / 2,
      y: g.y(b.count),
      title: t("chart.range", { from: fmtNum(b.from), to: fmtNum(b.to) }),
      lines: [plural(b.count, { one: "chart.players.one", other: "chart.players.other" })]
    }
  }
  return ChartFigure(h, {
    ...(o.key === undefined ? {} : { key: o.key }),
    width: g.W,
    height: g.H,
    draw: (hh, hover) => histogramSvg(hh, o, hover),
    tip,
    ...(o.caption === undefined ? {} : { caption: o.caption })
  })
}
