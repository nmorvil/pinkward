// The editable chip's component: a chip body that opens a popover panel. Loaded by `Chip.ts` on demand.
import { Popover as KitPopover } from "@effect/ui-kit"
import { Html } from "@effect/ui/html"
import { Schema } from "effect"
import { t } from "../i18n/index.ts"
import { closed, DisclosureModel, DisclosureMsg, disclosureUpdate, ignore } from "./disclosure.ts"
import { Icon } from "./Icon.ts"

export const EditableBase = Html.component({
  name: "EditableChip",
  props: Schema.Struct({ name: Schema.String, value: Schema.String }),
  model: DisclosureModel,
  message: DisclosureMsg,
  slots: ["body"],
  restore: closed
}).make({
  init: closed,
  update: disclosureUpdate,
  view: (h, model) => {
    const p = h.props
    return KitPopover(h, {
      props: { open: model.open, side: "bottom", align: "start", sideOffset: 6 },
      onEmit: {
        RequestedOpen: () => DisclosureMsg.RequestedOpen(),
        RequestedClose: () => DisclosureMsg.RequestedClose(),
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
