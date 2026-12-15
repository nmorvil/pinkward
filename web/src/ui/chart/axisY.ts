// The vertical axis: line, readable ticks, optional horizontal grid.
import type { Html } from "@effect/ui/html"
import { Seg, Txt } from "./marks.ts"
import type { Linear } from "./scale.ts"
import { textSize, tok } from "./token.ts"

export const AxisY = <M>(
  h: Html.H<M>,
  o: {
    readonly scale: Linear
    readonly x: number
    readonly gridRight?: number
    readonly format?: (n: number) => string
    readonly count?: number
  }
) => {
  const [y0, y1] = o.scale.range
  const dx = textSize() * 0.6 + tok("--chart-gap")
  return [
    o.gridRight !== undefined &&
    o.scale.ticks(o.count).map((t) =>
      Seg(h, { x1: o.x, x2: o.gridRight!, y1: o.scale(t), y2: o.scale(t), className: "grid" }).key(`gy${t}`)
    ),
    Seg(h, { x1: o.x, x2: o.x, y1: y0, y2: y1, className: "axis" }),
    o.scale.ticks(o.count).map((t) =>
      Txt(h, { x: o.x - dx, y: o.scale(t), anchor: "end", className: "tick", children: (o.format ?? String)(t) }).key(
        `ty${t}`
      )
    )
  ]
}
