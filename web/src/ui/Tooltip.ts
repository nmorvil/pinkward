// Tooltips, on an icon button or any short content. Focus and placement come from @effect/ui-kit.
import { UiSchema } from "@effect/ui"
import type { View } from "@effect/ui"
import { Tooltip as KitTooltip } from "@effect/ui-kit"
import { Html } from "@effect/ui/html"
import { Schema } from "effect"
import { IconButton, Kbd } from "./Button.ts"
import type { IconName } from "./Icon.ts"

const ignore = () => undefined

const TipMsg = UiSchema.TaggedEnum({
  RequestedOpenTip: {},
  RequestedCloseTip: {},
  ClickedTrigger: { touch: Schema.Boolean }
})
const TipEvents = UiSchema.TaggedEnum({ Clicked: {} })

const TooltipBase = Html.component({
  name: "Tooltip",
  props: Schema.Struct({
    label: Schema.String,
    shortcut: Schema.optional(Schema.String),
    icon: Schema.optional(Schema.String),
    /** `false`: a square icon button; `true`: the slot content, without background. */
    bare: Schema.optional(Schema.Boolean),
    side: Schema.optional(Schema.Literals(["top", "bottom"])),
    pressed: Schema.optional(Schema.Boolean),
    disabled: Schema.optional(Schema.Boolean)
  }),
  model: Schema.Struct({ open: Schema.Boolean }),
  message: TipMsg,
  events: TipEvents,
  slots: ["trigger"],
  restore: () => ({ open: false })
}).make({
  init: () => ({ open: false }),
  update: {
    RequestedOpenTip: ($) => $.evolve({ open: true }),
    RequestedCloseTip: ($) => $.evolve({ open: false }),
    // On touch there is no hover: tapping the button shows the tooltip (it closes by tapping elsewhere).
    ClickedTrigger: ($, { touch }) => $.evolve({ open: touch }).emit(TipEvents.Clicked())
  },
  view: (h, model) => {
    const p = h.props
    return KitTooltip(h, {
      props: { open: model.open, sideOffset: 6, delay: 350, side: p.side ?? "bottom" },
      onEmit: { RequestedOpen: () => TipMsg.RequestedOpenTip(), RequestedClose: () => TipMsg.RequestedCloseTip() },
      view: (tip) =>
        h.span.class("ui-tip").children(
          tip.trigger(
            (p.bare === true
              ? h.button.attr("type", "button").class("ui-tip-trigger").attr("aria-label", p.label).disabled(
                p.disabled === true
              )
              : IconButton(h, (p.icon ?? "info") as IconName, p.label, {
                ...(p.pressed === undefined ? {} : { pressed: p.pressed }),
                ...(p.disabled === undefined ? {} : { disabled: p.disabled })
              }).attr("title", undefined))
              .on("click", ({ pointerType }) => TipMsg.ClickedTrigger({ touch: pointerType === "touch" }))
          ).children(p.bare === true ? h.slots.trigger : false),
          tip.positioner(h.div).class("ui-pop-positioner").children(
            tip.popup(h.div).class("ui-pop ui-tip-popup").children(
              h.span.children(p.label),
              p.shortcut !== undefined && Kbd(h, p.shortcut)
            )
          )
        )
    })
  }
})

/** An icon button with its tooltip (name plus shortcut): the name also serves the screen reader. */
export const IconTip = <M>(
  h: Html.H<M>,
  o: {
    readonly key: string
    readonly icon: IconName
    readonly label: string
    readonly shortcut?: string
    readonly pressed?: boolean
    readonly disabled?: boolean
    readonly onClick?: M
  }
) =>
  TooltipBase(h, {
    key: o.key,
    props: {
      label: o.label,
      icon: o.icon,
      ...(o.shortcut === undefined ? {} : { shortcut: o.shortcut }),
      ...(o.pressed === undefined ? {} : { pressed: o.pressed }),
      ...(o.disabled === undefined ? {} : { disabled: o.disabled })
    },
    onEmit: { Clicked: () => o.onClick }
  })

/** A tooltip on any short content (a truncated name, a badge): it becomes a focusable button. */
export const Tooltip = <M, C extends View.Children<M>>(
  h: Html.H<M>,
  o: { readonly key: string; readonly label: string; readonly shortcut?: string; readonly children: C }
) =>
  TooltipBase(h, {
    key: o.key,
    props: { label: o.label, bare: true, ...(o.shortcut === undefined ? {} : { shortcut: o.shortcut }) },
    onEmit: { Clicked: ignore },
    slots: { trigger: h.span.children(o.children) }
  })
