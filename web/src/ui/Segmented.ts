// One choice among 2 to 5 options (14 d, 30 d, 60 d). The left and right arrows change the option and move focus.
import { Command, UiSchema } from "@effect/ui"
import { Html, HtmlCommand } from "@effect/ui/html"
import { Schema } from "effect"
import "./Segmented.css"

export interface SegmentedOption<V extends string> {
  readonly value: V
  readonly label: string
  readonly disabled?: boolean
}

const Props = Schema.Struct({
  label: Schema.String,
  value: Schema.String,
  options: Schema.Any,
  size: Schema.optional(Schema.Literals(["sm", "md"]))
})
type Props = {
  readonly label: string
  readonly value: string
  readonly options: ReadonlyArray<SegmentedOption<string>>
  readonly size?: "sm" | "md"
}

const Msg = UiSchema.TaggedEnum({
  Picked: { value: Schema.String, focus: Schema.Boolean }
})
const Events = UiSchema.TaggedEnum({ Picked: { value: Schema.String } })
const Option = Html.ref("SegmentedOption", "button")

const SegmentedBase = Html.component({
  name: "Segmented",
  props: Props,
  model: Schema.Struct({}),
  message: Msg,
  events: Events,
  restore: false
}).make({
  init: () => ({}),
  update: {
    Picked: ($, { value, focus }) =>
      (focus
        ? $.run(HtmlCommand.Focus.make({ ref: Option.at(value) }).pipe(Command.asNoop))
        : $).emit(Events.Picked({ value }))
  },
  view: (h) => {
    const p = h.props as Props
    const nextOf = (from: number, step: number) => {
      for (let n = 1; n <= p.options.length; n++) {
        const index = ((from + step * n) % p.options.length + p.options.length) % p.options.length
        const option = p.options[index]
        if (option !== undefined && option.disabled !== true && option.value !== p.value) return option
      }
      return undefined
    }
    return h.div
      .class(`ui-seg ${p.size ?? "md"}`)
      .attr("role", "radiogroup")
      .attr("aria-label", p.label)
      .children(
        p.options.map((x, i) =>
          h.button.key(x.value)
            .attr("type", "button")
            .class("ui-seg-opt")
            .attr("role", "radio")
            .attr("aria-checked", x.value === p.value ? "true" : "false")
            .attr("tabindex", x.value === p.value ? "0" : "-1")
            .disabled(x.disabled === true)
            .ref(Option.at(x.value))
            .on("click", Msg.Picked({ value: x.value, focus: false }))
            .on("keydown", ({ key }) => {
              const step = key === "ArrowRight" ? 1 : key === "ArrowLeft" ? -1 : 0
              if (step === 0) return undefined
              const next = nextOf(i, step)
              return next === undefined ? undefined : Msg.Picked({ value: next.value, focus: true })
            }, { preventDefault: true })
            .children(x.label)
        )
      )
  }
})

export const Segmented = <M, V extends string>(h: Html.H<M>, o: {
  readonly label: string
  readonly value: V
  readonly options: ReadonlyArray<SegmentedOption<V>>
  readonly onPick: (value: V) => M
  readonly size?: "sm" | "md"
}) =>
  SegmentedBase(h, {
    props: {
      label: o.label,
      value: o.value,
      options: o.options,
      ...(o.size === undefined ? {} : { size: o.size })
    },
    onEmit: { Picked: ({ value }) => o.onPick(value as V) }
  })
