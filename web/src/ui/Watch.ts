// The watchlist bricks: the star that marks a player, and a change since the last visit ("+32 LP", "▲ 12").
import type { Html } from "@effect/ui/html"
import { Icon } from "./Icon.ts"
import "./Watch.css"
import { num } from "../i18n/index.ts"

/**
 * The star of a player: filled when watched. `quiet`: in a table row, an unwatched star only shows when the row is
 * hovered or focused (always on touch screens). Its accessible name says what a click does.
 */
export const WatchStar = <M>(
  h: Html.H<M>,
  o: { readonly on: boolean; readonly label: string; readonly quiet?: boolean }
) =>
  h.button
    .attr("type", "button")
    .class(["ui-star", o.on && "on", o.quiet === true && "quiet"].filter(Boolean).join(" "))
    .attr("aria-pressed", o.on ? "true" : "false")
    .attr("aria-label", o.label)
    .attr("title", o.label)
    .children(Icon(h, "star", { size: 14 }))

/**
 * A change: an arrow and the signed number, `unit` after it. Up and down take the win and loss colours (a change of
 * rank or rating is a result); 0 is faint. `decimals` for a rating.
 */
export const Delta = <M>(
  h: Html.H<M>,
  value: number,
  o: { readonly unit?: string; readonly decimals?: number; readonly label?: string } = {}
) => {
  const dir = value > 0 ? "up" : value < 0 ? "down" : "flat"
  return h.span.class(`ui-delta ${dir}`).children(
    o.label !== undefined && h.span.class("ui-delta-label").children(o.label),
    dir !== "flat" && Icon(h, dir === "up" ? "arrow-up" : "arrow-down", { size: 11 }),
    h.span.class("mono").children(
      `${value > 0 ? "+" : value < 0 ? "−" : ""}${num(Math.abs(value), o.decimals ?? 0)}${o.unit ?? ""}`
    )
  )
}
