// A dropdown menu that manages its own opening: pick a value (`value` given)
// or trigger an action (without `value`). Keyboard, focus and placement come from @effect/ui-kit's Menu.
import { UiSchema } from "@effect/ui"
import { Menu } from "@effect/ui-kit"
import { Html } from "@effect/ui/html"
import { Schema } from "effect"
import { Button } from "./Button.ts"
import { Icon, type IconName } from "./Icon.ts"
import "./Select.css"
import { t } from "../i18n/index.ts"

const Item = Schema.Struct({
  value: Schema.String,
  label: Schema.String,
  /** A gray line on the right (a count, a shortcut). */
  hint: Schema.optional(Schema.String),
  disabled: Schema.optional(Schema.Boolean)
})
export type SelectItem = typeof Item.Type

const SelectProps = Schema.Struct({
  label: Schema.String,
  items: Schema.Array(Item),
  value: Schema.optional(Schema.String),
  /** The button text of an action menu. */
  trigger: Schema.optional(Schema.String),
  icon: Schema.optional(Schema.String),
  disabled: Schema.optional(Schema.Boolean),
  size: Schema.optional(Schema.Literals(["sm", "md"]))
})

const Msg = UiSchema.TaggedEnum({
  RequestedOpenMenu: {},
  RequestedCloseMenu: {},
  PickedMenuItem: { value: Schema.String }
})
const Events = UiSchema.TaggedEnum({ Picked: { value: Schema.String } })

const SelectBase = Html.component({
  name: "Select",
  props: SelectProps,
  model: Schema.Struct({ open: Schema.Boolean }),
  message: Msg,
  events: Events,
  restore: () => ({ open: false })
}).make({
  init: () => ({ open: false }),
  update: {
    RequestedOpenMenu: ($) => ($.props.disabled === true ? $.model : $.evolve({ open: true })),
    RequestedCloseMenu: ($) => $.evolve({ open: false }),
    PickedMenuItem: ($, { value }) => $.evolve({ open: false }).emit(Events.Picked({ value }))
  },
  view: (h, model) => {
    const p = h.props
    const current = p.value === undefined ? undefined : p.items.find((i) => i.value === p.value)
    const size = p.size ?? "md"
    return Menu(h, {
      props: {
        open: model.open,
        items: p.items.map(({ disabled, label, value }) => ({
          value,
          label,
          ...(disabled === true ? { disabled } : {})
        })),
        side: "bottom",
        align: "start",
        sideOffset: 4,
        ...(p.disabled === true ? { disabled: true } : {})
      },
      onEmit: {
        RequestedOpen: () => Msg.RequestedOpenMenu(),
        RequestedClose: () => Msg.RequestedCloseMenu(),
        Picked: ({ value }) => Msg.PickedMenuItem({ value }),
        Highlighted: () => undefined,
        RequestedQuery: () => undefined,
        Settled: () => undefined
      },
      view: (menu) =>
        h.span.class("ui-select").children(
          menu.trigger({
            element: Button(h, { size, className: "ui-select-trigger" })
              .attr(
                "aria-label",
                current === undefined ? p.label : t("select.current", { label: p.label, value: current.label })
              )
          }).children(
            p.icon !== undefined && Icon(h, p.icon as IconName, { size: 14 }),
            h.span.class("ui-select-current").children(
              p.value === undefined ? (p.trigger ?? p.label) : (current?.label ?? t("select.choose"))
            ),
            Icon(h, "chevron-down", { size: 12 })
          ),
          menu.positioner(h.div).class("ui-pop-positioner").children(
            menu.popup(h.div).class("ui-pop ui-menu").children(
              p.items.map((item) =>
                menu.item({
                  element: h.div.class("ui-menu-item").attr(
                    "aria-current",
                    item.value === p.value ? "true" : undefined
                  ),
                  value: item.value
                })
                  .children(
                    h.span.class("ui-menu-check").children(
                      item.value === p.value ? Icon(h, "check", { size: 12 }) : false
                    ),
                    h.span.class("ui-menu-label").children(item.label),
                    item.hint !== undefined && h.span.class("ui-menu-hint").children(item.hint)
                  )
              )
            )
          )
        )
    })
  }
})

export const Select = <M>(h: Html.H<M>, o: {
  readonly key: string
  readonly label: string
  readonly items: ReadonlyArray<SelectItem>
  readonly value?: string
  readonly trigger?: string
  readonly icon?: IconName
  readonly disabled?: boolean
  readonly size?: "sm" | "md"
  readonly onPick: (value: string) => M
}) =>
  SelectBase(h, {
    key: o.key,
    props: {
      label: o.label,
      items: o.items,
      ...(o.value === undefined ? {} : { value: o.value }),
      ...(o.trigger === undefined ? {} : { trigger: o.trigger }),
      ...(o.icon === undefined ? {} : { icon: o.icon }),
      ...(o.disabled === undefined ? {} : { disabled: o.disabled }),
      ...(o.size === undefined ? {} : { size: o.size })
    },
    onEmit: { Picked: ({ value }) => o.onPick(value) }
  })
