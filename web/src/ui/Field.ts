// The fields: text, search (with the ⌘K hint), checkbox, switch.
// They are stateless views: the page keeps the value and receives the message.
import type { Html } from "@effect/ui/html"
import { IconButton, Kbd } from "./Button.ts"
import { Icon } from "./Icon.ts"
import "./Field.css"
import { t } from "../i18n/index.ts"

export interface InputOptions<M> {
  readonly value: string
  readonly onInput: (value: string) => M
  readonly placeholder?: string
  readonly label: string
  readonly disabled?: boolean
  readonly invalid?: boolean
  readonly type?: "text" | "number"
  readonly size?: "sm" | "md"
  readonly mono?: boolean
}

/** A single-line text field. */
export const Input = <M>(h: Html.H<M>, o: InputOptions<M>) =>
  h.input
    .class(["ui-input", o.size ?? "md", o.mono === true && "mono"].filter(Boolean).join(" "))
    .attr("type", o.type ?? "text")
    .attr("aria-label", o.label)
    .attr("placeholder", o.placeholder)
    .attr("aria-invalid", o.invalid === true ? "true" : undefined)
    .disabled(o.disabled === true)
    .value(o.value)
    .on("input", ({ value }) => o.onInput(value))

const inputOf = <M>(h: Html.H<M>) => h.input

/** A search field: the magnifier, the text, the shortcut hint, a clear button. */
export const SearchInput = <M>(h: Html.H<M>, o: {
  readonly value: string
  readonly onInput: (value: string) => M
  readonly onClear?: M
  readonly placeholder?: string
  readonly label: string
  readonly hint?: string
  readonly id?: string
  /** So a component can set its own attributes or parts on the field (initial focus, keyboard). */
  readonly decorate?: (input: ReturnType<typeof inputOf<M>>) => ReturnType<typeof inputOf<M>>
  readonly size?: "md" | "lg"
}) => {
  const base = h.input
    .class("ui-search-input")
    .attr("type", "search")
    .attr("id", o.id)
    .attr("aria-label", o.label)
    .attr("placeholder", o.placeholder ?? t("field.search"))
    .attr("autocomplete", "off")
    .attr("spellcheck", "false")
  return h.label.class(o.size === "lg" ? "ui-search lg" : "ui-search").children(
    Icon(h, "search", { size: o.size === "lg" ? 16 : 14 }),
    (o.decorate === undefined ? base : o.decorate(base)).value(o.value).on("input", ({ value }) => o.onInput(value)),
    o.value !== "" && o.onClear !== undefined
      ? IconButton(h, "x", t("field.clear"), { size: "sm" }).on("click", o.onClear)
      : o.hint !== undefined && Kbd(h, o.hint)
  )
}

/**
 * A number typed or moved by steps: − and + around the field (no slider). `value` is the text ("" = no value); the
 * buttons start from `start` when it is empty and never go below `min`.
 */
export const Stepper = <M>(h: Html.H<M>, o: {
  readonly label: string
  readonly value: string
  readonly onChange: (value: string) => M
  readonly step: number
  readonly start?: number
  readonly min?: number
  readonly placeholder?: string
  /** Shows the label before the buttons (steppers stacked in a panel line up). */
  readonly showLabel?: boolean
}) => {
  const n = Number(o.value)
  const at = o.value.trim() === "" || !Number.isFinite(n) ? undefined : n
  const move = (d: number) => {
    const from = at ?? o.start ?? 0
    const next = at === undefined ? from : Math.round((from + d) / o.step) * o.step
    return o.onChange(String(Math.max(o.min ?? -Infinity, next)))
  }
  return h.div.class("ui-stepper").attr("role", "group").attr("aria-label", o.label).children(
    o.showLabel === true && h.span.class("ui-stepper-label").attr("aria-hidden", "true").children(o.label),
    IconButton(h, "minus", t("field.less", { label: o.label }), { size: "sm" })
      .disabled(at !== undefined && o.min !== undefined && at <= o.min).on("click", () => move(-o.step)),
    h.input.class("ui-input sm mono").attr("type", "text").attr("inputmode", "numeric").attr("aria-label", o.label)
      .attr("placeholder", o.placeholder).value(o.value)
      .on("input", ({ value }) => o.onChange(value.replace(/[^0-9]/g, ""))),
    IconButton(h, "plus", t("field.more", { label: o.label }), { size: "sm" }).on("click", () => move(o.step))
  )
}

/** A checkbox with its label: `.on("click", M)` to be set by the page. */
export const Checkbox = <M>(
  h: Html.H<M>,
  o: {
    readonly checked: boolean
    readonly label?: string
    readonly ariaLabel?: string
    readonly disabled?: boolean
    readonly mixed?: boolean
  }
) =>
  h.button
    .attr("type", "button")
    .class("ui-check")
    .attr("role", "checkbox")
    .attr("aria-checked", o.mixed === true ? "mixed" : o.checked ? "true" : "false")
    .attr("aria-label", o.label === undefined ? o.ariaLabel : undefined)
    .disabled(o.disabled === true)
    .children(
      h.span.class("ui-check-box").attr("aria-hidden", "true").children(
        o.mixed === true ? Icon(h, "minus", { size: 12 }) : o.checked ? Icon(h, "check", { size: 12 }) : false
      ),
      o.label !== undefined && h.span.class("ui-check-label").children(o.label)
    )

/** A switch with its label. */
export const Toggle = <M>(
  h: Html.H<M>,
  o: { readonly on: boolean; readonly label: string; readonly disabled?: boolean }
) =>
  h.button
    .attr("type", "button")
    .class("ui-toggle")
    .attr("role", "switch")
    .attr("aria-checked", o.on ? "true" : "false")
    .disabled(o.disabled === true)
    .children(
      h.span.class("ui-toggle-track").attr("aria-hidden", "true").children(h.span.class("ui-toggle-thumb")),
      h.span.class("ui-toggle-label").children(o.label)
    )
