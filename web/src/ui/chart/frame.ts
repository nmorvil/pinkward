// The adaptive SVG frame: a viewBox, an accessible name, and (for a card to export) a place in another SVG.
import type { Html } from "@effect/ui/html"
import type { HoverApi } from "./hover.ts"
import { noHover } from "./hover.ts"

export interface Place {
  readonly x: number
  readonly y: number
  readonly width: number
  readonly height: number
}

// An element's children are a flat list: primitives render nested lists, flattened here.
const flat = (x: unknown): ReadonlyArray<unknown> => (Array.isArray(x) ? x.flatMap(flat) : [x])

export const Chart = <M>(h: Html.H<M>, o: {
  readonly width: number
  readonly height: number
  readonly label: string
  readonly place?: Place
  readonly hover?: HoverApi
  readonly className?: string
  readonly children: unknown
}) => {
  const root = h.el("svg").attr("class", `ui-chart-svg${o.className === undefined ? "" : ` ${o.className}`}`)
    .attr("viewBox", `0 0 ${o.width} ${o.height}`).attr("role", "img").attr("aria-label", o.label)
  const placed = o.place === undefined
    ? root
    : root.attr("x", String(o.place.x)).attr("y", String(o.place.y)).attr("width", String(o.place.width)).attr(
      "height",
      String(o.place.height)
    )
  return (o.hover ?? noHover).root(placed).children(flat(o.children) as never)
}
