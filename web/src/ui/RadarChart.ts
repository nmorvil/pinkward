// The radar: a player's profile on 5 to 8 axes, a second player for comparison (gray dashed).
// It reads `Series` (common format, `chart/data.ts`): `pct` mode draws the percentiles, `raw` mode draws each
// axis at its own scale (the metric's `min` and `max`) and writes the raw values.
import type { Html } from "@effect/ui/html"
import { num, t } from "../i18n/index.ts"
import {
  anchorAt,
  angles,
  at,
  Chart,
  ChartFigure,
  Dot,
  fmtValue,
  type HoverApi,
  Legend,
  type Metric,
  noHover,
  type Place,
  Poly,
  polygon,
  Rings,
  type Series,
  share,
  textSize,
  type Tip,
  tok,
  Txt
} from "./chart/index.ts"

export interface RadarOptions {
  /** The player's series, then (optionally) the comparison's: same metrics, same order. */
  readonly series: ReadonlyArray<Series>
  readonly mode?: "pct" | "raw"
}

const LEVELS = [20, 40, 60, 80, 100]

const geo = (o: RadarOptions) => {
  const n = o.series[0]!.values.length
  const W = tok("--chart-radar-w")
  const H = tok("--chart-radar-h")
  const R = tok("--chart-radar-r")
  const raw = o.mode === "raw"
  const c = { cx: W / 2, cy: H / 2 }
  const angle = angles(n)
  /** The share (0 to 100) of axis `i` for series `s`. */
  const frac = (s: Series, i: number) => {
    const m = s.values[i]!
    return raw ? (m.value === null ? 0 : share(m.value, m.min ?? 0, m.max ?? 100)) : (m.pct ?? 0)
  }
  return { n, W, H, R, raw, c, angle, frac }
}

export const radarSvg = <M>(h: Html.H<M>, o: RadarOptions, hover: HoverApi = noHover, place?: Place) => {
  const g = geo(o)
  const [a, b] = o.series
  const axes = a!.values
  const gap = tok("--chart-label-gap")
  const rad = (v: number) => (g.R * Math.min(100, Math.max(0, v))) / 100
  return Chart(h, {
    width: g.W,
    height: g.H,
    hover,
    ...(place === undefined ? {} : { place }),
    className: "radar",
    label: (() => {
      const shown = (s: Series, i: number) => g.raw ? fmtValue(s.values[i]!) : num(Math.round(s.values[i]!.pct ?? 0))
      const metrics = axes.map((m, i) =>
        b === undefined
          ? t("chart.radar.axis", { label: m.label, a: shown(a!, i) })
          : t("chart.radar.axis.vs", { label: m.label, a: shown(a!, i), b: shown(b, i) })
      ).join(", ")
      return b === undefined
        ? t("chart.profile", { player: a!.player, metrics })
        : t("chart.profile.vs", { player: a!.player, other: b.player, metrics })
    })(),
    children: [
      Rings(h, { c: g.c, levels: LEVELS, radius: (l) => rad(l), n: g.n, angle: g.angle, spokes: true, outer: 100 }),
      !g.raw &&
      LEVELS.slice(0, 4).map((l) =>
        Txt(h, { x: g.c.cx + 3, y: g.c.cy - rad(l) - 6, className: "tick", children: num(l) }).key(`t${l}`)
      ),
      b !== undefined && Poly(h, { points: polygon(g.c, g.n, g.angle, (i) => rad(g.frac(b, i))), className: "cmp" }),
      Poly(h, { points: polygon(g.c, g.n, g.angle, (i) => rad(g.frac(a!, i))), className: "me" }),
      axes.map((m, i) => {
        const [vx, vy] = at(g.c, g.angle(i), rad(g.frac(a!, i)))
        const [lx, ly] = at(g.c, g.angle(i), g.R + gap)
        const { anchor } = anchorAt(g.angle(i))
        const v = (s: Series) => (g.raw ? fmtValue(s.values[i]!) : num(Math.round(s.values[i]!.pct ?? 0)))
        return hover.bind(h.el("g").key(m.metric).attr("tabindex", "0"), i).children(
          h.el("circle").attr("class", "ui-hit").attr("cx", lx.toFixed(1)).attr("cy", ly.toFixed(1)).attr(
            "r",
            String(textSize() * 2.2)
          ),
          m.pct !== null || g.raw
            ? Dot(h, { x: vx, y: vy, className: "me", ...(g.raw ? {} : { tone: m.pct }) })
            : false,
          Txt(h, { x: lx, y: ly, anchor, className: "label", children: m.label }),
          g.raw &&
            Txt(h, {
              x: lx,
              y: ly + textSize() * 1.2,
              anchor,
              className: "value",
              children: [v(a!), b === undefined ? "" : ` / ${v(b)}`]
            })
        )
      })
    ]
  })
}

export const radarTip = (o: RadarOptions, i: number): Tip => {
  const g = geo(o)
  const [a, b] = o.series
  const m: Metric = a!.values[i]!
  const [x, y] = at(g.c, g.angle(i), (g.R * g.frac(a!, i)) / 100)
  const line = (s: Series) => t("chart.player.value", { player: s.player, value: fmtValue(s.values[i]!) })
  return { x, y, title: m.label, lines: b === undefined ? [fmtValue(m)] : [line(a!), line(b)], pct: m.pct }
}

/** A player's profile; `caption`: the mode note under the chart. */
export const RadarChart = <M>(h: Html.H<M>, o: RadarOptions & { readonly caption?: string; readonly key?: string }) => {
  const g = geo(o)
  return ChartFigure(h, {
    ...(o.key === undefined ? {} : { key: o.key }),
    width: g.W,
    height: g.H,
    draw: (hh, hover) => radarSvg(hh, o, hover),
    tip: (i) => radarTip(o, i),
    ...(o.caption === undefined ? {} : { caption: o.caption }),
    legend: (hh) => Legend(hh, o.series.map((s, i) => ({ label: s.player, kind: i === 0 ? "solid" : "dashed" })))
  })
}
