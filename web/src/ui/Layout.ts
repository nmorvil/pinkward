// Layout: simple blocks to lay out components. A page never writes style.
import type { View } from "@effect/ui"
import type { Html } from "@effect/ui/html"
import "./Layout.css"

/** A titled section: title, help sentence, content. */
export const Section = <M, C extends View.Children<M>>(
  h: Html.H<M>,
  o: { readonly id?: string; readonly title: string; readonly text?: string; readonly children: C }
) =>
  h.section.class("ui-section").attr("id", o.id).attr("aria-labelledby", o.id === undefined ? undefined : `${o.id}-t`)
    .children(
      h.header.class("ui-section-head").children(
        h.h2.attr("id", o.id === undefined ? undefined : `${o.id}-t`).children(o.title),
        o.text !== undefined && h.p.children(o.text)
      ),
      o.children
    )

/** A row that wraps. */
export const Row = <M>(
  h: Html.H<M>,
  o: { readonly gap?: "sm" | "md" | "lg"; readonly align?: "start" | "center" | "end" } = {}
) => h.div.class(`ui-row gap-${o.gap ?? "md"} align-${o.align ?? "center"}`)

/** A column. */
export const Stack = <M>(h: Html.H<M>, o: { readonly gap?: "sm" | "md" | "lg" } = {}) =>
  h.div.class(`ui-stack gap-${o.gap ?? "md"}`)

/** A grid of equal columns. */
export const Grid = <M>(h: Html.H<M>, o: { readonly cols: 2 | 3 | 4 }) => h.div.class(`ui-grid cols-${o.cols}`)

/** A framed surface with a small title and an optional header action. */
export const Panel = <M, C extends View.Input<M>>(
  h: Html.H<M>,
  o: { readonly title?: string; readonly action?: View.Input<M>; readonly children: C }
) =>
  h.div.class("ui-panel").children(
    (o.title !== undefined || o.action !== undefined) &&
      h.div.class("ui-panel-head").children(
        o.title !== undefined && h.h3.class("ui-panel-title").children(o.title),
        o.action !== undefined && o.action
      ),
    o.children
  )

/** A text: tone (`muted` secondary, `faint` discreet), size, weight, mono digits. */
export const Text = <M>(
  h: Html.H<M>,
  o: {
    readonly tone?: "muted" | "faint"
    readonly size?: "sm" | "lg" | "xl"
    readonly strong?: boolean
    readonly mono?: boolean
  } = {}
) =>
  h.span.class(
    ["ui-text", o.tone, o.size, o.strong === true && "strong", o.mono === true && "mono"].filter(Boolean).join(" ")
  )

/**
 * Two blocks side by side, stretched to the same height (one column on a phone). `weight` gives the wider side.
 * Put `Panel`s in it: they fill the row.
 */
export const Split = <M>(h: Html.H<M>, o: { readonly weight?: "even" | "left" | "right" } = {}) =>
  h.div.class(`ui-split ${o.weight ?? "even"}`)

/** A bar of filters that stays at the top of the scrolling page. */
export const StickyBar = <M>(h: Html.H<M>, o: { readonly label: string; readonly className?: string }) =>
  h.div.class(o.className === undefined ? "ui-stickybar" : `ui-stickybar ${o.className}`).attr("role", "group").attr(
    "aria-label",
    o.label
  )
