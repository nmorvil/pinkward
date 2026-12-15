// A popover anchored to a button (column settings, short detail). Focus and placement come from @effect/ui-kit.
import { UiSchema } from "@effect/ui"
import type { View } from "@effect/ui"
import { Popover as KitPopover } from "@effect/ui-kit"
import { Html } from "@effect/ui/html"
import { Schema } from "effect"
import { Button, IconButton } from "./Button.ts"
import type { IconName } from "./Icon.ts"

const ignore = () => undefined

const PopMsg = UiSchema.TaggedEnum({ RequestedOpenPopover: {}, RequestedClosePopover: {} })

const PopoverBase = Html.component({
  name: "Popover",
  props: Schema.Struct({
    label: Schema.String,
    align: Schema.optional(Schema.Literals(["start", "end"])),
    icon: Schema.optional(Schema.String),
    trigger: Schema.optional(Schema.String)
  }),
  model: Schema.Struct({ open: Schema.Boolean }),
  message: PopMsg,
  slots: ["body"],
  restore: () => ({ open: false })
}).make({
  init: () => ({ open: false }),
  update: {
    RequestedOpenPopover: ($) => $.evolve({ open: true }),
    RequestedClosePopover: ($) => $.evolve({ open: false })
  },
  view: (h, model) => {
    const p = h.props
    return KitPopover(h, {
      props: { open: model.open, side: "bottom", align: p.align ?? "start", sideOffset: 6 },
      onEmit: {
        RequestedOpen: () => PopMsg.RequestedOpenPopover(),
        RequestedClose: () => PopMsg.RequestedClosePopover(),
        Settled: ignore
      },
      view: (popover) =>
        h.span.class("ui-popover").children(
          popover.trigger({
            element: (p.trigger === undefined
              ? IconButton(h, (p.icon ?? "more") as IconName, p.label)
              : Button(h, { ...(p.icon === undefined ? {} : { icon: p.icon as IconName }), label: p.trigger }).attr(
                "aria-label",
                p.label
              ))
          }),
          popover.portal(h.dialog)?.class("ui-layer bare").children(
            popover.positioner(h.div).class("ui-pop-positioner").children(
              popover.popup(h.div).class("ui-pop ui-popover-popup").children(
                popover.title(h.h2).class("sr-only").children(p.label),
                h.slots.body
              )
            )
          ) ?? false
        )
    })
  }
})

/** A panel anchored to a button (column settings, short detail). The content belongs to the page. */
export const Popover = <M, C extends View.Children<M>>(
  h: Html.H<M>,
  o: {
    readonly key: string
    readonly label: string
    readonly icon?: IconName
    readonly trigger?: string
    readonly align?: "start" | "end"
    readonly children: C
  }
) =>
  PopoverBase(h, {
    key: o.key,
    props: {
      label: o.label,
      ...(o.icon === undefined ? {} : { icon: o.icon }),
      ...(o.trigger === undefined ? {} : { trigger: o.trigger }),
      ...(o.align === undefined ? {} : { align: o.align })
    },
    slots: { body: h.div.class("ui-popover-body").children(o.children) }
  })
