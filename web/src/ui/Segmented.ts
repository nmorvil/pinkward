// One choice among 2 to 5 options (14 d, 30 d, 60 d). The left and right arrows change the option.
import type { Html } from "@effect/ui/html"
import "./Segmented.css"

export interface SegmentedOption<V extends string> {
  readonly value: V
  readonly label: string
  readonly disabled?: boolean
}

export const Segmented = <M, V extends string>(h: Html.H<M>, o: {
  readonly label: string
  readonly value: V
  readonly options: ReadonlyArray<SegmentedOption<V>>
  readonly onPick: (value: V) => M
  readonly size?: "sm" | "md"
}) =>
  h.div
    .class(`ui-seg ${o.size ?? "md"}`)
    .attr("role", "radiogroup")
    .attr("aria-label", o.label)
    .children(
      o.options.map((x, i) =>
        h.button.key(x.value)
          .attr("type", "button")
          .class("ui-seg-opt")
          .attr("role", "radio")
          .attr("aria-checked", x.value === o.value ? "true" : "false")
          .attr("tabindex", x.value === o.value ? "0" : "-1")
          .disabled(x.disabled === true)
          .on("click", o.onPick(x.value))
          .on("keydown", ({ key }) => {
            const step = key === "ArrowRight" ? 1 : key === "ArrowLeft" ? -1 : 0
            const next = step === 0 ? undefined : o.options[(i + step + o.options.length) % o.options.length]
            return next === undefined ? undefined : o.onPick(next.value)
          })
          .children(x.label)
      )
    )
