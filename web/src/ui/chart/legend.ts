// The legend: a key (solid line, dashed or point) and a name, never color alone.
import type { Html } from "@effect/ui/html"

export interface LegendItem {
  readonly label: string
  readonly kind?: "solid" | "dashed" | "dot"
}

export const Legend = <M>(h: Html.H<M>, items: ReadonlyArray<LegendItem>) =>
  h.div.class("ui-legend").children(
    items.map((it, i) =>
      h.span.key(String(i)).children(
        h.i.class(`ui-key ${it.kind ?? (i === 0 ? "solid" : "dashed")}`).attr("aria-hidden", "true"),
        it.label
      )
    )
  )
