// The filters: a Chip ("Role: Mid", removable, optionally editable in a panel) and the FilterBar (the page's
// controls in a fixed slot order, then the active-filter chips and Clear).
import { Component } from "@effect/ui"
import type { View } from "@effect/ui"
import type { Html } from "@effect/ui/html"
import { Icon } from "./Icon.ts"
import { Select, type SelectItem } from "./Select.ts"
import "./Chip.css"
import { t } from "../i18n/index.ts"

/** A filter chip. `onRemove` adds the remove button; the chip body opens to edit. */
export const Chip = <M>(
  h: Html.H<M>,
  o: { readonly key: string; readonly name: string; readonly value: string; readonly onEdit?: M; readonly onRemove?: M }
) =>
  h.span.key(o.key).class("ui-chip").children(
    h.button.attr("type", "button").class("ui-chip-body").attr(
      "aria-label",
      t("chip.edit", { name: o.name, value: o.value })
    )
      .on("click", () => o.onEdit).children(
        h.span.class("ui-chip-name").children(o.name),
        h.span.class("ui-chip-value").children(o.value)
      ),
    o.onRemove !== undefined &&
      h.button.attr("type", "button").class("ui-chip-x").attr("aria-label", t("chip.remove", { name: o.name })).on(
        "click",
        o.onRemove
      ).children(Icon(h, "x", { size: 12 }))
  )

const EditableBase = Component.lazy(
  "EditableChip",
  () => import("./EditableBase.ts").then((m) => m.EditableBase)
)

/** A filter chip edited in a panel: `edit` is the panel's content (the page's controls). */
export const EditableChip = <M, C extends View.Children<M>>(
  h: Html.H<M>,
  o: { readonly key: string; readonly name: string; readonly value: string; readonly edit: C; readonly onRemove?: M }
) =>
  h.span.key(o.key).class("ui-chip").children(
    EditableBase(h, {
      key: "edit",
      props: { name: o.name, value: o.value },
      slots: { body: h.div.class("ui-chip-pop-body").children(o.edit) },
      fallback: () =>
        h.span.class("ui-chip-edit").children(
          h.button.attr("type", "button").class("ui-chip-body")
            .attr("aria-label", t("chip.edit", { name: o.name, value: o.value })).children(
              h.span.class("ui-chip-name").children(o.name),
              h.span.class("ui-chip-value").children(o.value),
              Icon(h, "chevron-down", { size: 12 })
            )
        )
    }),
    o.onRemove !== undefined &&
      h.button.attr("type", "button").class("ui-chip-x").attr("aria-label", t("chip.remove", { name: o.name })).on(
        "click",
        o.onRemove
      ).children(Icon(h, "x", { size: 12 }))
  )

export interface FilterChip<M> {
  readonly key: string
  readonly name: string
  readonly value: string
  readonly onRemove: M
  /** The content of the chip's panel: with it, the chip opens to change the filter. */
  readonly edit?: View.Children<M, never>
}

type Slot<M> = View.Children<M, never>[number] | View.Children<M, never>
const slotChildren = <M>(slot: Slot<M> | undefined): ReadonlyArray<View.Children<M, never>[number]> =>
  slot === undefined
    ? []
    : Array.isArray(slot)
    ? slot as ReadonlyArray<View.Children<M, never>[number]>
    : [slot as View.Children<M, never>[number]]

/**
 * The one filter bar of the application. The controls take fixed, named slots, rendered in this order:
 * `period` (always first), `role`, `rank` (rank or LP), `champion`, `filters` (extra scope filters such as
 * watched/tracked), then `view` (view options such as axes, rating, category), pushed to the end.
 * Below, `chips` shows every active filter as a removable chip, with Clear when any is active and an optional
 * add menu (`available`/`onAdd`). All controls use the small size. The bar is sticky under the page title and
 * its rows scroll horizontally on a phone.
 */
export const FilterBar = <M>(h: Html.H<M>, o: {
  readonly label?: string
  readonly period?: Slot<M>
  readonly role?: Slot<M>
  readonly rank?: Slot<M>
  readonly champion?: Slot<M>
  readonly filters?: Slot<M>
  readonly view?: Slot<M>
  readonly chips?: ReadonlyArray<FilterChip<M>>
  readonly available?: ReadonlyArray<SelectItem>
  readonly onAdd?: (value: string) => M
  readonly onClear?: M
  /** Tells two bars of one screen apart (their menus are components). */
  readonly key?: string
  /** Sticky under the page title (default); the showcase turns it off. */
  readonly sticky?: boolean
}) => {
  const chips = o.chips ?? []
  const controls = [
    ...slotChildren(o.period),
    ...slotChildren(o.role),
    ...slotChildren(o.rank),
    ...slotChildren(o.champion),
    ...slotChildren(o.filters)
  ]
  const view = slotChildren(o.view)
  const hasAdd = o.available !== undefined && o.onAdd !== undefined
  const showChips = chips.length > 0 || hasAdd
  const className = ["ui-filterbar", o.sticky === false && "static"].filter(Boolean).join(" ")
  return h.div.class(className).attr("role", "group").attr("aria-label", o.label ?? t("filterbar.label")).children(
    (controls.length > 0 || view.length > 0) &&
      h.div.class("ui-fb-controls").children(
        ...controls,
        view.length > 0 && h.div.class("ui-fb-view").children(view)
      ),
    showChips &&
      h.div.class("ui-fb-chips").children(
        Icon(h, "filter", { size: 14 }),
        chips.map((c) => c.edit === undefined ? Chip(h, c) : EditableChip(h, { ...c, edit: c.edit })),
        hasAdd &&
          Select(h, {
            key: o.key === undefined ? "add-filter" : `add-filter-${o.key}`,
            label: t("filterbar.add"),
            trigger: t("filterbar.trigger"),
            icon: "plus",
            items: o.available!,
            size: "sm",
            onPick: o.onAdd!
          }),
        chips.length > 0 && o.onClear !== undefined &&
          h.button.attr("type", "button").class("ui-filterbar-clear").on("click", o.onClear).children(
            t("filterbar.clear")
          )
      )
  )
}
