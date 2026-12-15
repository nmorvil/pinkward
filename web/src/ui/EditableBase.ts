// The editable chip's component: a chip body that opens a popover panel. Loaded by `Chip.ts` on demand.
import { UiSchema } from "@effect/ui"
import { Popover as KitPopover } from "@effect/ui-kit"
import { Html } from "@effect/ui/html"
import { Schema } from "effect"
import { t } from "../i18n/index.ts"
import { Icon } from "./Icon.ts"

const ignore = () => undefined
const EditMsg = UiSchema.TaggedEnum({ RequestedOpenEditor: {}, RequestedCloseEditor: {} })

export const EditableBase = Html.component({
  name: "EditableChip",
  props: Schema.Struct({ name: Schema.String, value: Schema.String }),
  model: Schema.Struct({ open: Schema.Boolean }),
  message: EditMsg,
  slots: ["body"],
  restore: () => ({ open: false })
}).make({
  init: () => ({ open: false }),
  update: {
    RequestedOpenEditor: ($) => $.evolve({ open: true }),
    RequestedCloseEditor: ($) => $.evolve({ open: false })
  },
  view: (h, model) => {
    const p = h.props
    return KitPopover(h, {
      props: { open: model.open, side: "bottom", align: "start", sideOffset: 6 },
      onEmit: {
        RequestedOpen: () => EditMsg.RequestedOpenEditor(),
        RequestedClose: () => EditMsg.RequestedCloseEditor(),
        Settled: ignore
      },
      view: (popover) =>
        h.span.class("ui-chip-edit").children(
          popover.trigger({
            element: h.button.attr("type", "button").class("ui-chip-body")
              .attr("aria-label", t("chip.edit", { name: p.name, value: p.value }))
          }).children(
            h.span.class("ui-chip-name").children(p.name),
            h.span.class("ui-chip-value").children(p.value),
            Icon(h, "chevron-down", { size: 12 })
          ),
          popover.portal(h.dialog)?.class("ui-layer bare").children(
            popover.positioner(h.div).class("ui-pop-positioner").children(
              popover.popup(h.div).class("ui-pop ui-chip-pop").children(
                popover.title(h.h2).class("sr-only").children(p.name),
                h.slots.body
              )
            )
          ) ?? false
        )
    })
  }
})
