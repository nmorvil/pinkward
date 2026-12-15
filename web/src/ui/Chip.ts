// The filters: a Chip ("Role: Mid", removable, optionally editable in a panel) and the FilterBar (the chips plus
// "+ Filter").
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

/** The filter bar: the active chips, the "+ Filter" menu and "Clear all". */
export const FilterBar = <M>(h: Html.H<M>, o: {
  readonly chips: ReadonlyArray<FilterChip<M>>
  readonly available: ReadonlyArray<SelectItem>
  readonly onAdd: (value: string) => M
  readonly onClear?: M
  /** Tells two bars of one screen apart (their menus are components). */
  readonly key?: string
}) =>
  h.div.class("ui-filterbar").attr("role", "group").attr("aria-label", t("filterbar.label")).children(
    Icon(h, "filter", { size: 14 }),
    o.chips.map((c) => c.edit === undefined ? Chip(h, c) : EditableChip(h, { ...c, edit: c.edit })),
    Select(h, {
      key: o.key === undefined ? "add-filter" : `add-filter-${o.key}`,
      label: t("filterbar.add"),
      trigger: t("filterbar.trigger"),
      icon: "plus",
      items: o.available,
      size: "sm",
      onPick: o.onAdd
    }),
    o.chips.length > 1 && o.onClear !== undefined &&
      h.button.attr("type", "button").class("ui-filterbar-clear").on("click", o.onClear).children(t("filterbar.clear"))
  )
