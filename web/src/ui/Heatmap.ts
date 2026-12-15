// Heatmap: a grid of rows by columns, one coloured cell per value. `colorOf` chooses the colour class of a value
// (`pctClass` for percentiles, `rampClass` for a density): composition, not variants. Hover shows the cell's value.
import type { Html } from "@effect/ui/html"
import { t } from "../i18n/index.ts"
import { Chart } from "./chart/frame.ts"
import { ChartFigure, type HoverApi, noHover, type Tip } from "./chart/hover.ts"
import { Bar, Txt } from "./chart/marks.ts"
import { band } from "./chart/scale.ts"
import { textSize, tok } from "./chart/token.ts"
import { pctTone } from "./Percentile.ts"
import "./chart/chart2.css"

export interface HeatmapOptions {
  readonly rows: ReadonlyArray<string>
  readonly cols: ReadonlyArray<string>
  /** `values[row][col]`, `null` for no data. */
  readonly values: ReadonlyArray<ReadonlyArray<number | null>>
  /** The colour class of a value: `pctClass`, or `(v) => rampClass(v, max)`. */
  readonly colorOf: (value: number) => string
  /** Written in the cell; no text when absent. */
  readonly format?: (value: number) => string
  readonly title: string
}

/** The percentile colour class (`tone-0` to `tone-4`). */
export const pctClass = (value: number) => `tone-${pctTone(value)}`

const geometry = (o: HeatmapOptions) => {
  const W = tok("--chart-w-narrow")
  const ts = textSize()
  const left = W * 0.2
  const top = ts * 3
  const rowH = tok("--chart-bars-row")
  const H = top + o.rows.length * rowH + ts
  return {
    W,
    H,
    ts,
    left,
    top,
    x: band(o.cols as Array<string>, [left, W - tok("--chart-pad") / 2], 0.1),
    y: band(o.rows as Array<string>, [top, H - ts], 0.1)
  }
}

const cells = (o: HeatmapOptions) =>
  o.rows.flatMap((r, ri) => o.cols.map((c, ci) => ({ r, c, ri, ci, v: o.values[ri]?.[ci] ?? null })))

export const heatmapSvg = <M>(
  h: Html.H<M>,
  o: HeatmapOptions,
  hover: HoverApi = noHover,
  place?: { x: number; y: number; width: number; height: number }
) => {
  const g = geometry(o)
  const all = cells(o)
  return Chart(h, {
    width: g.W,
    height: g.H,
    hover,
    className: "heatmap",
    ...(place === undefined ? {} : { place }),
    label: t("heatmap.label", { title: o.title, rows: o.rows.length, cols: o.cols.length }),
    children: [
      o.cols.map((c) =>
        Txt(h, { x: g.x(c) + g.x.size / 2, y: g.top - g.ts * 1.2, anchor: "middle", className: "note", children: c })
          .key(`c${c}`)
      ),
      o.rows.map((r) =>
        Txt(h, { x: g.left - g.ts, y: g.y(r) + g.y.size / 2, anchor: "end", className: "strong", children: r }).key(
          `r${r}`
        )
      ),
      all.map((cell, i) =>
        hover.bind(h.el("g").key(`${cell.ri}:${cell.ci}`), i).children(
          Bar(h, {
            x: g.x(cell.c),
            y: g.y(cell.r),
            width: g.x.size,
            height: g.y.size,
            className: `cell ${cell.v === null ? "" : o.colorOf(cell.v)}${hover.active === i ? " on" : ""}`
          }),
          cell.v !== null && o.format !== undefined &&
            Txt(h, {
              x: g.x(cell.c) + g.x.size / 2,
              y: g.y(cell.r) + g.y.size / 2,
              anchor: "middle",
              className: `value on-tone ${o.colorOf(cell.v)}`,
              children: o.format(cell.v)
            })
        )
      )
    ]
  })
}

export const Heatmap = <M>(h: Html.H<M>, o: HeatmapOptions & { readonly key?: string; readonly caption?: string }) => {
  const g = geometry(o)
  const all = cells(o)
  const tip = (i: number): Tip | undefined => {
    const c = all[i]
    return c === undefined || c.v === null
      ? undefined
      : { x: g.x(c.c) + g.x.size / 2, y: g.y(c.r), title: `${c.r}, ${c.c}`, lines: [o.format?.(c.v) ?? String(c.v)] }
  }
  return ChartFigure(h, {
    ...(o.key === undefined ? {} : { key: o.key }),
    width: g.W,
    height: g.H,
    draw: (hh, hover) => heatmapSvg(hh, o, hover),
    tip,
    ...(o.caption === undefined ? {} : { caption: o.caption })
  })
}
