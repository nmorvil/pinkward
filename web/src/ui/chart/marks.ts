// The marks: point, bar, slice, polygon, line, segment, text. No color or thickness here: classes
// (`chart.css`) and a percentile's tone (`tone-N`, hence `--pct-N`).
import type { Html } from "@effect/ui/html"
import { pctTone } from "../Percentile.ts"
import { tok } from "./token.ts"

/** A mark's tone: a percentile, or `"none"` for a metric with no good side. */
export type Tone = number | "none" | null

const cls = (base: string, extra?: string, tone?: Tone) =>
  [base, extra, tone === undefined || tone === null ? undefined : `tone-${tone === "none" ? "none" : pctTone(tone)}`]
    .filter(Boolean).join(" ")

/** A point. `size: "hi"` for a highlighted point. `tone`: a percentile that colors the point. */
export const Dot = <M>(
  h: Html.H<M>,
  o: {
    readonly x: number
    readonly y: number
    readonly size?: "md" | "hi"
    readonly radius?: number
    readonly className?: string
    readonly tone?: Tone
  }
) =>
  h.el("circle").attr("class", cls("ui-dot", o.className, o.tone)).attr("cx", o.x.toFixed(1)).attr("cy", o.y.toFixed(1))
    .attr("r", String(o.radius ?? tok(o.size === "hi" ? "--chart-dot-r-hi" : "--chart-dot-r")))

export const Bar = <M>(
  h: Html.H<M>,
  o: {
    readonly x: number
    readonly y: number
    readonly width: number
    readonly height: number
    readonly className?: string
    readonly tone?: Tone
  }
) =>
  h.el("rect").attr("class", cls("ui-bar", o.className, o.tone)).attr("x", o.x.toFixed(1)).attr("y", o.y.toFixed(1))
    .attr("width", Math.max(0, o.width).toFixed(1)).attr("height", Math.max(0, o.height).toFixed(1))

/** A slice or any path (`d`). */
export const Shape = <M>(
  h: Html.H<M>,
  o: { readonly d: string; readonly className?: string; readonly tone?: Tone }
) => h.el("path").attr("class", cls("ui-shape", o.className, o.tone)).attr("d", o.d)

export const Poly = <M>(h: Html.H<M>, o: { readonly points: string; readonly className?: string }) =>
  h.el("polygon").attr("class", cls("ui-poly", o.className)).attr("points", o.points)

/** A polyline; with `area`, the surface under the line down to `baseline`. */
export const Line = <M>(
  h: Html.H<M>,
  o: {
    readonly points: ReadonlyArray<readonly [number, number]>
    readonly className?: string
    readonly area?: { readonly baseline: number }
  }
) => {
  const d = o.points.map(([x, y], i) => `${i === 0 ? "M" : "L"}${x.toFixed(1)} ${y.toFixed(1)}`).join("")
  const last = o.points[o.points.length - 1]
  const first = o.points[0]
  return o.area === undefined || last === undefined || first === undefined
    ? h.el("path").attr("class", cls("ui-line", o.className)).attr("d", d)
    : h.el("path").attr("class", cls("ui-area", o.className)).attr(
      "d",
      `${d}L${last[0].toFixed(1)} ${o.area.baseline}L${first[0].toFixed(1)} ${o.area.baseline}Z`
    )
}

export const Seg = <M>(
  h: Html.H<M>,
  o: { readonly x1: number; readonly y1: number; readonly x2: number; readonly y2: number; readonly className?: string }
) =>
  h.el("line").attr("class", cls("ui-seg-mark", o.className)).attr("x1", o.x1.toFixed(1)).attr("y1", o.y1.toFixed(1))
    .attr("x2", o.x2.toFixed(1)).attr("y2", o.y2.toFixed(1))

export const Txt = <M>(
  h: Html.H<M>,
  o: {
    readonly x: number
    readonly y: number
    readonly anchor?: "start" | "middle" | "end"
    readonly className?: string
    readonly tone?: Tone
    readonly children: unknown
  }
) =>
  h.el("text").attr("class", cls("ui-txt", o.className, o.tone)).attr("x", o.x.toFixed(1)).attr("y", o.y.toFixed(1))
    .attr("text-anchor", o.anchor ?? "start").attr("dominant-baseline", "central").children(o.children as never)

// ---- A player's mark: a render function, passed to the chart. Changing it does not touch the chart. ----
/** What the chart gives a mark: hover, highlight, size (the wanted radius, read from `--chart-mark-r`). */
export interface MarkState {
  readonly active: boolean
  readonly highlight: boolean
  readonly size: number
}

/** Renders a player's mark at `at`; `datum` is the player as the chart receives it. */
// oxlint-disable-next-line typescript/no-explicit-any
export type Mark<D = any> = (
  h: Html.H<any>,
  at: { readonly x: number; readonly y: number },
  datum: D,
  state: MarkState
) => unknown

const stateClass = (s: MarkState) =>
  [s.highlight ? "hi" : "muted", s.active ? "on" : undefined].filter(Boolean).join(" ")

/** A simple point. */
export const DotMark: Mark = (h, at, _datum, s) => Dot(h, { ...at, radius: s.size, className: stateClass(s) })

/** A circle with the first letter of the nickname (the default mark of player charts). */
export const InitialMark: Mark<{ readonly label: string }> = (h, at, d, s) =>
  h.el("g").children(
    Dot(h, { ...at, radius: s.size, className: stateClass(s) }),
    Txt(h, { ...at, anchor: "middle", className: "letter", children: (Array.from(d.label)[0] ?? "?").toUpperCase() })
  )
