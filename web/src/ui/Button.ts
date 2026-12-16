// The buttons. `primary`: white, black text (a screen's only primary action).
// `secondary`: surface and hairline. `ghost`: no background. Sizes `sm` (24 px) and `md` (28 px).
// `pending` keeps the button width and disables it.
import type { Html } from "@effect/ui/html"
import { Icon, type IconName } from "./Icon.ts"
import "./Button.css"

export type ButtonVariant = "primary" | "secondary" | "ghost"
export type ButtonSize = "sm" | "md"

export interface ButtonOptions {
  readonly variant?: ButtonVariant
  readonly size?: ButtonSize
  readonly icon?: IconName
  readonly label?: string
  /** The shortcut, shown after the text ("⌘↵"). */
  readonly kbd?: string
  readonly pending?: boolean
  readonly disabled?: boolean
  readonly pressed?: boolean
  readonly block?: boolean
  readonly type?: "button" | "submit"
  /** An extra class, for a component built on the button. */
  readonly className?: string
}

const cls = (o: ButtonOptions, extra = "") =>
  [
    "ui-btn",
    o.variant ?? "secondary",
    o.size ?? "md",
    extra,
    o.className,
    o.block === true && "block",
    o.pending === true && "pending"
  ]
    .filter(Boolean).join(" ")

/** A shortcut key ("⌘K"). */
export const Kbd = <M>(h: Html.H<M>, key: string) => h.kbd.class("ui-kbd").children(key)

/** A button: `Button(h, { variant: "primary", label: "Comparer" }).on("click", M)`. */
export const Button = <M>(h: Html.H<M>, o: ButtonOptions = {}) =>
  h.button
    .attr("type", o.type ?? "button")
    .class(cls(o))
    .disabled(o.disabled === true || o.pending === true)
    .attr("aria-busy", o.pending === true ? "true" : undefined)
    .attr("aria-pressed", o.pressed === undefined ? undefined : o.pressed ? "true" : "false")
    .children(
      o.icon !== undefined && Icon(h, o.icon, { size: 14 }),
      o.label !== undefined && h.span.class("ui-btn-label").children(o.label),
      o.kbd !== undefined && Kbd(h, o.kbd),
      o.pending === true && h.span.class("ui-spin").attr("aria-hidden", "true")
    )

/** A square icon-only button: its accessible name is required. */
export const IconButton = <M>(
  h: Html.H<M>,
  icon: IconName,
  label: string,
  o: Omit<ButtonOptions, "icon" | "label" | "kbd" | "block"> = {}
) =>
  h.button
    .attr("type", o.type ?? "button")
    .class(cls({ variant: "ghost", ...o }, "icon"))
    .attr("aria-label", label)
    .attr("title", label)
    .disabled(o.disabled === true || o.pending === true)
    .attr("aria-pressed", o.pressed === undefined ? undefined : o.pressed ? "true" : "false")
    .children(o.pending === true ? h.span.class("ui-spin") : Icon(h, icon, { size: 14 }))

/** A file picker that looks like a button (its input is hidden inside the label). */
export const FileButton = <M>(
  h: Html.H<M>,
  o: Omit<ButtonOptions, "type" | "pressed" | "pending"> & {
    readonly accept?: string
    readonly onFile: (file: File) => M
  }
) =>
  h.label.class(cls({ ...o, className: ["ui-file", o.className].filter(Boolean).join(" ") })).children(
    h.input.attr("type", "file").attr("accept", o.accept).class("sr-only").value("").on(
      "change",
      ({ files }) => files[0] === undefined ? undefined : o.onFile(files[0])
    ),
    o.icon !== undefined && Icon(h, o.icon, { size: 14 }),
    o.label !== undefined && h.span.class("ui-btn-label").children(o.label)
  )

/** A link that looks like a button. */
export const LinkButton = <M>(
  h: Html.H<M>,
  href: string,
  o: Omit<ButtonOptions, "pending" | "type" | "pressed"> & { readonly external?: boolean } = {}
) =>
  h.a
    .attr("href", href)
    .class(cls(o))
    .attr("target", o.external === true ? "_blank" : undefined)
    .attr("rel", o.external === true ? "noreferrer" : undefined)
    .children(
      o.icon !== undefined && Icon(h, o.icon, { size: 14 }),
      o.label !== undefined && h.span.class("ui-btn-label").children(o.label),
      o.external === true && Icon(h, "external", { size: 12 })
    )
