// Axes, ticks, grid and rings.
import type { Html } from "@effect/ui/html"
import { num } from "../../i18n/index.ts"
import { Seg, Txt } from "./marks.ts"
import type { Center } from "./polar.ts"
import { at, points } from "./polar.ts"
import type { Linear } from "./scale.ts"
import { textSize, tok } from "./token.ts"

/** A number in the current locale (decimal separator included). */
export const fmtNum = (n: number, decimals = 1) => num(n, decimals)

/** The horizontal axis: line, readable ticks, unit; with `gridTop`, the vertical grid up to that y. */
export const AxisX = <M>(
  h: Html.H<M>,
  o: {
    readonly scale: Linear
    readonly y: number
    readonly gridTop?: number
    readonly unit?: string
    readonly decimals?: number
    readonly count?: number
  }
) => {
  const [x0, x1] = o.scale.range
  const ticks = o.scale.ticks(o.count)
  const dy = textSize() + tok("--chart-gap") * 3
  return [
    o.gridTop !== undefined &&
    ticks.map((t) =>
      Seg(h, { x1: o.scale(t), x2: o.scale(t), y1: o.gridTop!, y2: o.y, className: "grid" }).key(`gx${t}`)
    ),
    Seg(h, { x1: x0, x2: x1, y1: o.y, y2: o.y, className: "axis" }),
    ticks.map((t) =>
      Txt(h, {
        x: o.scale(t),
        y: o.y + dy,
        anchor: "middle",
        className: "tick",
        children: fmtNum(t, t % 1 === 0 ? 0 : (o.decimals ?? 1))
      }).key(`tx${t}`)
    ),
    o.unit !== undefined && Txt(h, { x: x1, y: o.y + dy * 2, anchor: "end", className: "tick", children: o.unit })
  ]
}

/** The reference rings (circles, or `n`-sided polygons) and, optionally, the spokes. */
export const Rings = <M>(
  h: Html.H<M>,
  o: {
    readonly c: Center
    readonly levels: ReadonlyArray<number>
    readonly radius: (level: number) => number
    readonly n?: number
    readonly angle?: (i: number) => number
    readonly spokes?: boolean
    readonly outer?: number
    readonly dotted?: boolean
  }
) => [
  o.levels.map((l) =>
    o.n === undefined || o.angle === undefined
      ? h.el("circle").key(`r${l}`).attr(
        "class",
        `ui-ring${l === o.outer ? " outer" : ""}${o.dotted === true ? " dotted" : ""}`
      ).attr("cx", String(o.c.cx)).attr("cy", String(o.c.cy)).attr("r", String(o.radius(l)))
      : h.el("polygon").key(`r${l}`).attr("class", `ui-ring${l === o.outer ? " outer" : ""}`).attr(
        "points",
        points(Array.from({ length: o.n }, (_, i) => at(o.c, o.angle!(i), o.radius(l))))
      )
  ),
  o.spokes === true && o.n !== undefined && o.angle !== undefined && Array.from({ length: o.n }, (_, i) => {
    const [x, y] = at(o.c, o.angle!(i), o.radius(Math.max(...o.levels)))
    return Seg(h, { x1: o.c.cx, y1: o.c.cy, x2: x, y2: y, className: "spoke" }).key(`s${i}`)
  })
]
