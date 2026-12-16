// The command palette (⌘K): find a player or go to a screen. Arrows to choose,
// Enter to confirm, Escape to close. The search ignores case and accents.
import { UiSchema } from "@effect/ui"
import { Html } from "@effect/ui/html"
import { Schema } from "effect"
import { fold, t } from "../i18n/index.ts"
import { IconButton, Kbd } from "./Button.ts"
import { DialogFrame } from "./Dialog.ts"
import { SearchInput } from "./Field.ts"
import { Icon, type IconName } from "./Icon.ts"

export interface CommandItem {
  readonly id: string
  /** The group: "Screens", "Players"... */
  readonly group: string
  readonly label: string
  readonly sub?: string
  readonly icon?: IconName
  /** A decorative image before the label (e.g. a champion portrait); takes the place of `icon`. */
  readonly image?: string
}

const ItemSchema = Schema.Struct({
  id: Schema.String,
  group: Schema.String,
  label: Schema.String,
  sub: Schema.optional(Schema.String),
  icon: Schema.optional(Schema.String),
  image: Schema.optional(Schema.String)
})

const Props = Schema.Struct({
  open: Schema.Boolean,
  items: Schema.Array(ItemSchema),
  placeholder: Schema.optional(Schema.String)
})
const Msg = UiSchema.TaggedEnum({
  UpdatedQuery: { value: Schema.String },
  HoveredItem: { index: Schema.Number },
  ClickedItem: { index: Schema.Number },
  PressedKey: { key: Schema.String },
  RequestedCloseDialog: {}
})
const Events = UiSchema.TaggedEnum({ Picked: { id: Schema.String }, RequestedClose: {} })

const MAX = 40

const resultsOf = (items: ReadonlyArray<CommandItem>, query: string) => {
  const q = fold(query.trim())
  const found = q === ""
    ? items
    : items.filter((i) => fold(i.label).includes(q) || (i.sub !== undefined && fold(i.sub).includes(q)))
  return found.slice(0, MAX)
}

/** The palette as a component (`shell.ts` loads it on first use with `Component.lazy`). */
export const CommandPaletteComponent = Html.component({
  name: "CommandPalette",
  props: Props,
  model: Schema.Struct({ query: Schema.String, index: Schema.Number }),
  message: Msg,
  events: Events,
  restore: () => ({ query: "", index: 0 })
}).make({
  init: () => ({ query: "", index: 0 }),
  update: {
    UpdatedQuery: ($, { value }) => $.evolve({ query: value, index: 0 }),
    HoveredItem: ($, { index }) => $.evolve({ index }),
    ClickedItem: ($, { index }) => {
      const item = resultsOf($.props.items as ReadonlyArray<CommandItem>, $.model.query)[index]
      return item === undefined ? $.model : $.evolve({ query: "", index: 0 }).emit(Events.Picked({ id: item.id }))
    },
    PressedKey: ($, { key }) => {
      const results = resultsOf($.props.items as ReadonlyArray<CommandItem>, $.model.query)
      const n = results.length
      if (key === "ArrowDown") return $.evolve({ index: n === 0 ? 0 : ($.model.index + 1) % n })
      if (key === "ArrowUp") return $.evolve({ index: n === 0 ? 0 : ($.model.index - 1 + n) % n })
      const item = results[$.model.index]
      return item === undefined ? $.model : $.evolve({ query: "", index: 0 }).emit(Events.Picked({ id: item.id }))
    },
    RequestedCloseDialog: ($) => $.evolve({ query: "", index: 0 }).emit(Events.RequestedClose())
  },
  view: (h, model) => {
    const p = h.props
    const results = resultsOf(p.items as ReadonlyArray<CommandItem>, model.query)
    const groups: Array<{ group: string; rows: Array<{ item: CommandItem; index: number }> }> = []
    results.forEach((item, index) => {
      const g = groups.find((x) => x.group === item.group)
      if (g === undefined) groups.push({ group: item.group, rows: [{ item, index }] })
      else g.rows.push({ item, index })
    })
    const optionId = (i: number) => h.id("opt", i)
    return DialogFrame(h, {
      open: p.open,
      onClose: Msg.RequestedCloseDialog(),
      viewportClass: "ui-cmd-viewport",
      popupClass: "ui-pop ui-cmd",
      content: (d) => [
        d.title(h.h2).class("sr-only").children(t("palette.title")),
        d.close(IconButton(h, "x", t("dialog.close"), { className: "ui-cmd-close" })),
        SearchInput(h, {
          size: "lg",
          label: t("field.search"),
          placeholder: p.placeholder ?? t("palette.placeholder"),
          value: model.query,
          onInput: (value) => Msg.UpdatedQuery({ value }),
          decorate: (input) =>
            d.initialFocus(input)
              .attr("type", "text")
              .attr("role", "combobox").attr("aria-expanded", "true").attr("aria-controls", h.id("list"))
              .attr("aria-activedescendant", results.length > 0 ? optionId(model.index) : undefined)
              .on("keydown", ({ composing, key }) =>
                !composing && (key === "ArrowDown" || key === "ArrowUp" || key === "Enter")
                  ? Msg.PressedKey({ key })
                  : undefined, { preventDefault: true })
        }),
        h.div.class("ui-cmd-list").attr("id", h.id("list")).attr("role", "listbox").attr(
          "aria-label",
          t("palette.results")
        )
          .children(
            groups.map((g) =>
              h.div.key(g.group).class("ui-cmd-group").attr("role", "group").attr("aria-label", g.group).children(
                h.p.class("ui-cmd-group-label ui-overline").attr("aria-hidden", "true").children(g.group),
                g.rows.map(({ index, item }) =>
                  h.div.key(item.id).attr("id", optionId(index)).class("ui-cmd-row").attr("role", "option").attr(
                    "aria-selected",
                    index === model.index ? "true" : "false"
                  )
                    .on("mouseenter", () => Msg.HoveredItem({ index }))
                    .on("click", Msg.ClickedItem({ index }))
                    .children(
                      item.image !== undefined
                        ? h.img.class("ui-cmd-image").attr("src", item.image).attr("alt", "").attr("width", "18").attr(
                          "height",
                          "18"
                        ).attr("loading", "lazy").attr("decoding", "async")
                        : Icon(h, (item.icon ?? "chevron-right") as IconName, { size: 14 }),
                      h.span.class("ui-cmd-label").children(item.label),
                      item.sub !== undefined && h.span.class("ui-cmd-sub").children(item.sub),
                      index === model.index && Kbd(h, "↵")
                    )
                )
              )
            ),
            results.length === 0 && h.p.class("ui-cmd-none").children(t("palette.none"))
          )
      ]
    })
  }
})

export const CommandPalette = <M>(h: Html.H<M>, o: {
  readonly open: boolean
  readonly items: ReadonlyArray<CommandItem>
  readonly placeholder?: string
  readonly onPick: (id: string) => M
  readonly onClose: M
}) =>
  CommandPaletteComponent(h, {
    props: { open: o.open, items: o.items, ...(o.placeholder === undefined ? {} : { placeholder: o.placeholder }) },
    onEmit: { Picked: ({ id }) => o.onPick(id), RequestedClose: () => o.onClose }
  })
