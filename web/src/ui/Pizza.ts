// The pizza: one slice per metric, radial length = percentile, color = `pctTone`, value in the slice (ink
// `--pct-N-ink`). Slices grouped by family (`group` of the common format), family name on an outer arc.
import type { Html } from "@effect/ui/html"
import { num, t } from "../i18n/index.ts"
import {
  anchorAt,
  angles,
  arc,
  at,
  Chart,
  ChartFigure,
  fmtValue,
  groupsOf,
  type HoverApi,
  noHover,
  type Place,
  Rings,
  sector,
  Seg,
  type Series,
  Shape,
  textSize,
  type Tip,
  tok,
  Txt
} from "./chart/index.ts"

export interface PizzaOptions {
  readonly series: Series
  /** A unique accessible name (the id of the text arcs). */
  readonly id?: string
}

const geo = (o: PizzaOptions) => {
  const W = tok("--chart-pizza-w")
  const H = tok("--chart-pizza-h")
  const n = o.series.values.length
  const angle = angles(n)
  return {
    W,
    H,
    R: tok("--chart-pizza-r"),
    c: { cx: W / 2, cy: H / 2 },
    n,
    angle,
    famR: tok("--chart-pizza-r") + tok("--chart-pizza-family"),
    labelR: tok("--chart-pizza-r") + tok("--chart-pizza-label"),
    gap: 0.012
  }
}

export const pizzaSvg = <M>(h: Html.H<M>, o: PizzaOptions, hover: HoverApi = noHover, place?: Place) => {
  const g = geo(o)
  const vs = o.series.values
  const id = o.id ?? "pz"
  const fams = groupsOf(vs).map((name) => ({
    name,
    from: vs.findIndex((m) => (m.group ?? "") === name),
    to: vs.findLastIndex((m) => (m.group ?? "") === name) + 1
  }))
  const rad = (i: number) => (g.R * Math.max(2, vs[i]!.pct ?? 0)) / 100
  const slice = (i: number, r: number) => sector(g.c, g.angle(i) + g.gap, g.angle(i + 1) - g.gap, r)
  return Chart(h, {
    width: g.W,
    height: g.H,
    hover,
    ...(place === undefined ? {} : { place }),
    className: "pizza",
    label: t("chart.profile", {
      player: o.series.player,
      metrics: vs.map((m) =>
        t("chart.metric.value", { label: m.label, pct: num(Math.round(m.pct ?? 0)), value: fmtValue(m) })
      )
        .join("; ")
    }),
    children: [
      vs.map((_m, i) => Shape(h, { d: slice(i, g.R), className: "track" }).key(`t${i}`)),
      Rings(h, { c: g.c, levels: [25, 50, 75], radius: (l) => (g.R * l) / 100, dotted: true }),
      fams.length > 1 && fams.map((f, k) => {
        const a = g.angle(f.from)
        const [x, y] = at(g.c, a, g.R)
        const [x2, y2] = at(g.c, a, g.R + textSize() * 0.9)
        return [
          Seg(h, { x1: g.c.cx, y1: g.c.cy, x2: x, y2: y, className: "gap" }).key(`g${k}`),
          Seg(h, { x1: x, y1: y, x2: x2, y2: y2, className: "sep" }).key(`s${k}`)
        ]
      }),
      vs.map((m, i) => {
        const r = rad(i)
        const mid = (g.angle(i) + g.angle(i + 1)) / 2
        // Inside when the number fits the slice at its height (depth and width), else just outside it, in the ink.
        const ts = textSize()
        const inside = r > ts * 3.2 && (r - ts * 1.2) * (g.angle(i + 1) - g.angle(i)) > ts * 2
        const [tx, ty] = at(g.c, mid, inside ? r - ts * 1.2 : r + ts)
        return hover.bind(h.el("g").key(m.metric), i).children(
          h.el("path").attr("class", "ui-hit").attr("d", sector(g.c, g.angle(i), g.angle(i + 1), g.R)),
          Shape(h, {
            d: slice(i, r),
            tone: m.neutral === true ? "none" : m.pct,
            ...(hover.active === i ? { className: "on" } : {})
          }),
          Txt(h, {
            x: tx,
            y: ty,
            anchor: "middle",
            className: inside ? "value on-tone" : "value",
            children: String(Math.round(m.pct ?? 0))
          })
        )
      }),
      vs.map((m, i) => {
        const mid = (g.angle(i) + g.angle(i + 1)) / 2
        const [x0, y] = at(g.c, mid, g.labelR)
        const { anchor: a0, side } = anchorAt(mid)
        // Two slices either side of the vertical would print their centred labels over each other: lean outward.
        const cos = Math.cos(mid)
        const lean = a0 === "middle" && Math.abs(cos) > 0.03
        const anchor = lean ? (cos > 0 ? "start" : "end") : a0
        const x = lean ? x0 + Math.sign(cos) * textSize() * 0.4 : x0
        const dy = side * textSize() * 0.9
        return [
          Txt(h, { x, y: y + dy - textSize() * 0.6, anchor, className: "strong", children: m.label }).key(`l${i}`),
          Txt(h, { x, y: y + dy + textSize() * 0.7, anchor, className: "note", children: fmtValue(m) }).key(`v${i}`)
        ]
      }),
      fams.map((f, k) => {
        const a0 = g.angle(f.from) + 0.02
        const a1 = g.angle(f.to) - 0.02
        const bottom = Math.sin((a0 + a1) / 2) > 0
        const r = g.famR + (bottom ? textSize() * 0.8 : 0)
        const pid = `${id}-fam${k}`
        return h.el("g").key(`f${k}`).children(
          h.el("path").attr("id", pid).attr("d", arc(g.c, a0, a1, r, bottom)).attr("fill", "none"),
          h.el("text").attr("class", "ui-txt family").attr("text-anchor", "middle").children(
            h.el("textPath").attr("href", `#${pid}`).attr("startOffset", "50%").children(f.name)
          )
        )
      })
    ]
  })
}

export const pizzaTip = (o: PizzaOptions, i: number): Tip => {
  const g = geo(o)
  const m = o.series.values[i]!
  const [x, y] = at(g.c, (g.angle(i) + g.angle(i + 1)) / 2, (g.R * (m.pct ?? 0)) / 100)
  return {
    x,
    y,
    title: m.full ?? m.label,
    lines: [fmtValue(m)],
    pct: m.pct,
    ...(m.neutral === true ? { neutral: true } : {})
  }
}

export const PizzaChart = <M>(h: Html.H<M>, o: PizzaOptions & { readonly key?: string; readonly caption?: string }) => {
  const g = geo(o)
  return ChartFigure(h, {
    ...(o.key === undefined ? {} : { key: o.key }),
    width: g.W,
    height: g.H,
    draw: (hh, hover) => pizzaSvg(hh, o, hover),
    tip: (i) => pizzaTip(o, i),
    ...(o.caption === undefined ? {} : { caption: o.caption })
  })
}
