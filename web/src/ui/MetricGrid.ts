// A dense grid of metrics: one section per category, one line per metric (name, value, percentile bar, games).
// Everything is visible without a click; the eye scans the color. The comparison can reuse it.
import type { View } from "@effect/ui"
import type { Html } from "@effect/ui/html"
import { tok } from "./chart/token.ts"
import { Icon } from "./Icon.ts"
import { PercentileCell } from "./Percentile.ts"
import "./MetricGrid.css"

export interface MetricGridRow {
  readonly key: string
  /** The abbreviation, or the full name. */
  readonly label: string
  /** The full name and the description, on hover. */
  readonly title: string
  /** The metric page: when set, the name is a link. */
  readonly href?: string
  /** The full name and what the metric measures: a card on hover (pointer), or on a click or a tap. */
  readonly detail?: { readonly name: string; readonly description: string }
  /** The value with its unit. */
  readonly value: string
  readonly pct: number | null
  /** No good side: the percentile is not colored. */
  readonly neutral?: boolean
  readonly games: string
  /** The steadiness ("±2,1"), small, in the line and on hover. */
  readonly spread?: string
}

export interface MetricGridGroup {
  readonly key: string
  readonly label: string
  readonly rows: ReadonlyArray<MetricGridRow>
}

/**
 * The sections cut in `n` columns, in their order, so that the tallest column is as low as possible: what the
 * balancing of `column-count` finds. `lines`: each section's lines (its header included). Gives each column's lines
 * and sections.
 */
const balance = (lines: ReadonlyArray<number>, n: number, line: number, gap: number) => {
  const height = (from: number, to: number) => {
    let l = 0
    for (let i = from; i < to; i++) l += lines[i]!
    return l * line + Math.max(0, to - from - 1) * gap
  }
  // The best cut of the sections from `from` on in `k` columns (a handful of sections: tried in full).
  const best = (from: number, k: number): { readonly tallest: number; readonly cuts: ReadonlyArray<number> } => {
    if (k === 1) return { tallest: height(from, lines.length), cuts: [] }
    let found = { tallest: Infinity, cuts: [] as ReadonlyArray<number> }
    for (let to = from; to <= lines.length; to++) {
      const rest = best(to, k - 1)
      const tallest = Math.max(height(from, to), rest.tallest)
      if (tallest < found.tallest) found = { tallest, cuts: [to, ...rest.cuts] }
    }
    return found
  }
  const bounds = [0, ...best(0, n).cuts, lines.length]
  return bounds.slice(1).map((to, i) => {
    const from = bounds[i]!
    return { lines: lines.slice(from, to).reduce((a, b) => a + b, 0), sections: to - from }
  })
}

/**
 * The height of the grid in `n` columns, in CSS: the tallest column of the balanced cut (1 px of slack for rounding).
 * The sections then flow down the columns in their order (`flex-wrap`), as `column-count` would place them, but laid
 * out once: balancing columns lays the grid out several times.
 */
const heightIn = (lines: ReadonlyArray<number>, n: number) =>
  `max(${
    balance(lines, n, tok("--row-h"), tok("--s6")).filter((c) => c.sections > 0)
      .map((c) => `calc(${c.lines} * var(--row-h) + ${c.sections - 1} * var(--s6))`).join(", ")
  }) + 1px`

export const MetricGrid = <M>(h: Html.H<M>, o: {
  readonly label: string
  /** The column titles, in each section's header. */
  readonly columns: { readonly value: string; readonly pct: string; readonly games: string }
  readonly groups: ReadonlyArray<MetricGridGroup>
}) => {
  const lines = o.groups.map((g) => g.rows.length + 1)
  return h.div.class("ui-mgrid").attr("role", "list").attr("aria-label", o.label).attr(
    "style",
    lines.length === 0 ? undefined : `--mgrid-h2:calc(${heightIn(lines, 2)});--mgrid-h3:calc(${heightIn(lines, 3)})`
  ).children(
    o.groups.map((g) =>
      h.section.key(g.key).class("ui-mgrid-group").attr("role", "listitem").attr("aria-label", g.label).children(
        h.h4.class("ui-mgrid-row ui-mgrid-head ui-overline").children(
          h.span.class("ui-mgrid-label").children(g.label),
          h.span.class("ui-mgrid-value").children(o.columns.value),
          h.span.class("ui-mgrid-pct").children(o.columns.pct),
          h.span.class("ui-mgrid-games").children(o.columns.games)
        ),
        g.rows.map((r) => {
          const title = r.spread === undefined ? r.title : `${r.title} (${r.spread})`
          const id = `mg-${g.key}-${r.key}`
          const cells = (label: View.Content<M>): ReadonlyArray<View.Content<M>> => [
            label,
            h.span.class("ui-mgrid-value mono").children(r.value),
            h.span.class("ui-mgrid-pct").children(PercentileCell(h, r.pct, r.neutral)),
            h.span.class("ui-mgrid-games mono").children(r.games)
          ]
          const pop = r.detail !== undefined &&
            h.div.class("ui-mgrid-pop").attr("id", id).attr("popover", "auto").children(
              h.strong.class("ui-mgrid-pop-name").children(r.detail.name),
              r.detail.description !== "" && h.p.children(r.detail.description),
              r.spread !== undefined && h.p.class("ui-mgrid-pop-note mono").children(r.spread)
            )
          // Hover with a pointer: the same card under the line, without a click (CSS, see MetricGrid.css).
          const hint = r.detail !== undefined &&
            h.div.class("ui-mgrid-hint").attr("aria-hidden", "true").children(
              h.strong.class("ui-mgrid-pop-name").children(r.detail.name),
              r.detail.description !== "" && h.p.children(r.detail.description),
              r.spread !== undefined && h.p.class("ui-mgrid-pop-note mono").children(r.spread)
            )
          const titled = r.detail === undefined ? title : undefined
          if (r.href !== undefined) {
            return h.div.key(r.key).class("ui-mgrid-item").children(
              h.div.class("ui-mgrid-row").attr("title", titled).children(
                cells(
                  h.span.class("ui-mgrid-label ui-mgrid-label-cell").children(
                    h.a.class("ui-mgrid-link").attr("href", r.href).children(r.label),
                    r.detail !== undefined &&
                      h.button.class("ui-mgrid-more").attr("type", "button").attr("popovertarget", id).attr(
                        "aria-label",
                        r.detail.name
                      ).children(Icon(h, "info", { size: 12 }))
                  )
                ),
                pop
              ),
              hint
            )
          }
          if (r.detail === undefined) {
            return h.div.key(r.key).class("ui-mgrid-row").attr("title", title).children(
              cells(h.span.class("ui-mgrid-label").children(r.label))
            )
          }
          // The browser's popover: opened by the line, closed by a tap or a click anywhere else, or Escape.
          return h.div.key(r.key).class("ui-mgrid-item").children(
            h.button.class("ui-mgrid-row").attr("type", "button").attr("popovertarget", id)
              .children(cells(h.span.class("ui-mgrid-label").children(r.label))),
            pop,
            hint
          )
        })
      )
    )
  )
}
