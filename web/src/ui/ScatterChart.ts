// Scatter plot: two metrics, one mark per player. Median lines in x and y cut four quadrants (optional labels),
// highlighted players are named without overlapping, an optional trend line, hover shows the name and both values.
import type { Html } from "@effect/ui/html"
import { num, t } from "../i18n/index.ts"
import { AxisX } from "./chart/axis.ts"
import { AxisY } from "./chart/axisY.ts"
import { linearFit, median } from "./chart/bin.ts"
import { Chart } from "./chart/frame.ts"
import { ChartFigure, type HoverApi, noHover, type Tip } from "./chart/hover.ts"
import { InitialMark, type Mark, Seg, Txt } from "./chart/marks.ts"
import { placeLabels } from "./chart/place.ts"
import { linear } from "./chart/scale.ts"
import { textSize, textWidth, tok } from "./chart/token.ts"
import "./chart/plane.css"

export interface ScatterPoint {
  readonly id: string
  readonly label: string
  readonly x: number
  readonly y: number
  readonly highlight?: boolean
  /** Anything a custom mark needs (a champion, a rank). */
  readonly data?: unknown
}

export interface ScatterAxis {
  readonly label: string
  readonly unit?: string
  readonly decimals?: number
}

export interface ScatterOptions {
  readonly points: ReadonlyArray<ScatterPoint>
  readonly x: ScatterAxis
  readonly y: ScatterAxis
  readonly title: string
  /** How to draw a player: `(h, at, datum, state) => element`. `InitialMark` by default. */
  readonly mark?: Mark<ScatterPoint>
  /** Optional labels of the four quadrants (cut by the medians). */
  readonly quadrants?: { readonly tl?: string; readonly tr?: string; readonly bl?: string; readonly br?: string }
  /** Names the highlighted players (default true). */
  readonly labels?: boolean
  /** Where the two quadrant lines cut (the medians of the points by default). */
  readonly cut?: { readonly x?: number; readonly y?: number }
  /** The axes' domains (the points' extent by default). */
  readonly domain?: {
    readonly x?: readonly [number, number]
    readonly y?: readonly [number, number]
  }
  readonly trend?: boolean
}

const geometry = (o: ScatterOptions) => {
  const W = tok("--chart-w")
  const H = tok("--chart-scatter-h")
  const ts = textSize()
  const left = ts * 4.5
  const top = ts * 2.5
  const right = tok("--chart-pad")
  const axisY = H - ts * 4
  const extent = (vs: ReadonlyArray<number>) => {
    if (vs.length === 0) return [0, 100] as const
    const lo = Math.min(...vs)
    const hi = Math.max(...vs)
    const pad = (hi - lo || 1) * 0.06
    return [lo - pad, hi + pad] as const
  }
  const x = linear(o.domain?.x ?? extent(o.points.map((p) => p.x)), [left, W - right])
  const y = linear(o.domain?.y ?? extent(o.points.map((p) => p.y)), [axisY, top])
  return {
    W,
    H,
    ts,
    left,
    top,
    right,
    axisY,
    x,
    y,
    r: tok("--chart-scatter-r"),
    mx: o.cut?.x ?? median(o.points.map((p) => p.x)),
    my: o.cut?.y ?? median(o.points.map((p) => p.y))
  }
}

export const scatterSvg = <M>(
  h: Html.H<M>,
  o: ScatterOptions,
  hover: HoverApi = noHover,
  place?: { x: number; y: number; width: number; height: number }
) => {
  const g = geometry(o)
  const mark = o.mark ?? InitialMark
  const draw = (p: ScatterPoint, i: number) =>
    hover
      .bind(h.el("g").key(p.id), i)
      .children(
        mark(h, { x: g.x(p.x), y: g.y(p.y) }, p, {
          highlight: p.highlight === true,
          active: hover.active === i,
          size: g.r
        }) as never
      )
  const highlighted = o.points.map((p, i) => ({ p, i })).filter(({ p }) => p.highlight === true)
  const named = o.labels === false ? [] : highlighted
  const lh = g.ts * 1.5
  const labels = placeLabels(
    named.map(({ p }) => ({ x: g.x(p.x), y: g.y(p.y), w: textWidth(p.label), h: lh })),
    {
      bounds: { x: g.left, y: g.top, w: g.W - g.left - g.right, h: g.axisY - g.top },
      offset: g.r + tok("--chart-gap") * 2,
      obstacles: highlighted.map(({ p }) => ({ x: g.x(p.x) - g.r, y: g.y(p.y) - g.r, w: 2 * g.r, h: 2 * g.r }))
    }
  )
  const fit = o.trend === true ? linearFit(o.points) : undefined
  const [x0, x1] = g.x.domain
  const q = o.quadrants ?? {}
  const gap = g.ts * 0.8
  return Chart(h, {
    width: g.W,
    height: g.H,
    hover,
    className: "scatter",
    ...(place === undefined ? {} : { place }),
    label: t("scatter.label", { title: o.title, n: o.points.length }),
    children: [
      AxisX(h, {
        scale: g.x,
        y: g.axisY,
        gridTop: g.top,
        ...(o.x.unit === undefined ? {} : { unit: o.x.unit }),
        decimals: o.x.decimals ?? 0
      }),
      AxisY(h, { scale: g.y, x: g.left, gridRight: g.W - g.right, format: (v) => num(v, o.y.decimals ?? 0) }),
      Txt(h, { x: g.left, y: g.top - g.ts * 1.2, className: "note", children: `${o.y.label}${o.y.unit ?? ""}` }),
      Txt(h, { x: g.W - g.right, y: g.axisY + g.ts * 3.4, anchor: "end", className: "note", children: o.x.label }),
      Seg(h, { x1: g.x(g.mx), x2: g.x(g.mx), y1: g.top, y2: g.axisY, className: "dashed" }),
      Seg(h, { x1: g.left, x2: g.W - g.right, y1: g.y(g.my), y2: g.y(g.my), className: "dashed" }),
      q.tl !== undefined && Txt(h, { x: g.left + gap, y: g.top + gap, className: "quadrant", children: q.tl }),
      q.tr !== undefined &&
      Txt(h, { x: g.W - g.right - gap, y: g.top + gap, anchor: "end", className: "quadrant", children: q.tr }),
      q.bl !== undefined && Txt(h, { x: g.left + gap, y: g.axisY - gap, className: "quadrant", children: q.bl }),
      q.br !== undefined &&
      Txt(h, { x: g.W - g.right - gap, y: g.axisY - gap, anchor: "end", className: "quadrant", children: q.br }),
      fit !== undefined &&
      Seg(h, {
        x1: g.x(x0),
        y1: g.y(fit.slope * x0 + fit.intercept),
        x2: g.x(x1),
        y2: g.y(fit.slope * x1 + fit.intercept),
        className: "trend"
      }),
      o.points.map((p, i) => (p.highlight === true ? false : draw(p, i))),
      highlighted.map(({ p, i }) => draw(p, i)),
      labels.map((b, k) =>
        Txt(h, {
          x: b.anchor === "start" ? b.x : b.anchor === "end" ? b.x + b.w : b.x + b.w / 2,
          y: b.y + b.h / 2,
          anchor: b.anchor,
          className: "strong",
          children: named[k]!.p.label
        }).key(`l${k}`)
      )
    ]
  })
}

export const scatterTip = (o: ScatterOptions, i: number): Tip => {
  const g = geometry(o)
  const p = o.points[i]!
  return {
    x: g.x(p.x),
    y: g.y(p.y),
    title: p.label,
    lines: [
      `${o.x.label}: ${num(p.x, o.x.decimals ?? 0)}${o.x.unit ?? ""}`,
      `${o.y.label}: ${num(p.y, o.y.decimals ?? 0)}${o.y.unit ?? ""}`
    ]
  }
}

export const ScatterChart = <M>(
  h: Html.H<M>,
  o: {
    readonly key?: string
    readonly options: ScatterOptions
    readonly caption?: string
    readonly onPick?: (point: ScatterPoint) => M
  }
) => {
  const g = geometry(o.options)
  const pick = o.onPick
  return ChartFigure(h, {
    ...(o.key === undefined ? {} : { key: o.key }),
    width: g.W,
    height: g.H,
    draw: (hh, hover) => scatterSvg(hh, o.options, hover),
    tip: (i) => scatterTip(o.options, i),
    ...(o.caption === undefined ? {} : { caption: o.caption }),
    ...(pick === undefined ? {} : { onPick: (i: number) => pick(o.options.points[i]!) })
  })
}
