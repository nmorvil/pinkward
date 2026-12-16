// Short lists and comparisons as plain tables: a handful of rows that do not need the virtualized `DataTable`.
// `ListRows`: champion pool, duos, recent games. `CompareRows`: two players' percentiles face to face.
import type { Html } from "@effect/ui/html"
import { PercentileCell } from "./Percentile.ts"
import "./List.css"
import { num } from "../i18n/index.ts"

export interface ListColumn {
  readonly key: string
  readonly label: string
  readonly align?: "right"
  /** The column that takes the remaining width. */
  readonly grow?: boolean
  /** Hidden on a phone (the cell keeps its place in `cells`). */
  readonly hideOnPhone?: boolean
  /** A column that keeps room for a percentile cell (number and bar). */
  readonly wide?: boolean
}

export interface ListRow<M = never> {
  readonly key: string
  /** One cell per column, in order. */
  readonly cells: ReadonlyArray<unknown>
  /** Makes the row a link. */
  readonly href?: string
  /** Makes the row a button: the message sent when it is picked. */
  readonly onPick?: M
  /** The row is the current choice (a filter that is on). */
  readonly active?: boolean
}

const cellClass = (c: ListColumn) =>
  [c.align, c.grow === true && "grow", c.hideOnPhone === true && "hide-sm", c.wide === true && "wide"].filter(Boolean)
    .join(" ")

/** A small table: discreet header, one row per item, optional link per row. */
export const ListRows = <M>(h: Html.H<M>, o: {
  readonly label: string
  readonly columns: ReadonlyArray<ListColumn>
  readonly rows: ReadonlyArray<ListRow<M>>
}) =>
  h.div.class("ui-list-wrap").children(
    h.table.class("ui-list").attr("aria-label", o.label).children(
      h.thead.children(
        h.tr.class("ui-overline").children(
          o.columns.map((c) => h.th.key(c.key).attr("scope", "col").class(cellClass(c)).children(c.label))
        )
      ),
      h.tbody.children(
        o.rows.map((r) =>
          h.tr.key(r.key).class(
            [
              (r.href !== undefined || r.onPick !== undefined) && "link",
              r.active === true && "active"
            ].filter(Boolean).join(" ")
          ).attr("aria-current", r.active === true ? "true" : undefined)
            .on("click", () => r.onPick).children(
              r.cells.map((cell, i) => {
                const c = o.columns[i]!
                const td = h.td.key(c.key).class(cellClass(c))
                return td.children(
                  r.href !== undefined && i === 0
                    ? h.a.class("ui-list-link").attr("href", r.href).children(cell as never)
                    : r.onPick !== undefined && i === 0
                    ? h.button.attr("type", "button").class("ui-list-link").children(cell as never)
                    : (cell as never)
                )
              })
            )
        )
      )
    )
  )

export interface CompareItem {
  readonly key: string
  readonly label: string
  /** No good side: the percentiles are not colored. */
  readonly neutral?: boolean
  readonly a: number | null
  readonly b: number | null
}

export interface CompareGroup {
  readonly key: string
  readonly label: string
  readonly rows: ReadonlyArray<CompareItem>
}

/** The gap from which a difference is highlighted. */
export const BIG_GAP = 20

/** Two percentiles per metric, grouped, with the gap (a minus b) highlighted when it is large. */
export const CompareRows = <M>(h: Html.H<M>, o: {
  readonly label: string
  readonly a: string
  readonly b: string
  readonly gap: string
  readonly groups: ReadonlyArray<CompareGroup>
}) =>
  h.table.class("ui-cmp").attr("aria-label", o.label).children(
    h.thead.children(
      h.tr.class("ui-overline").children(
        h.th.attr("scope", "col").children(""),
        h.th.attr("scope", "col").class("right").children(h.span.class("ui-cmp-a").children(o.a)),
        h.th.attr("scope", "col").class("right").children(h.span.class("ui-cmp-b").children(o.b)),
        h.th.attr("scope", "col").class("right").children(o.gap)
      )
    ),
    o.groups.map((g) =>
      h.tbody.key(g.key).children(
        h.tr.class("ui-cmp-group ui-overline").children(
          h.th.attr("colspan", "4").attr("scope", "colgroup").children(g.label)
        ),
        g.rows.map((r) => {
          const gap = r.a !== null && r.b !== null ? Math.round(r.a) - Math.round(r.b) : null
          const big = gap !== null && Math.abs(gap) >= BIG_GAP
          return h.tr.key(r.key).children(
            h.th.attr("scope", "row").class("ui-cmp-label").children(r.label),
            h.td.class(gap !== null && gap > 0 && big ? "right lead" : "right").children(
              PercentileCell(h, r.a, r.neutral)
            ),
            h.td.class(gap !== null && gap < 0 && big ? "right lead" : "right").children(
              PercentileCell(h, r.b, r.neutral)
            ),
            h.td.class(big ? "right gap big mono" : "right gap mono").children(
              gap === null ? "–" : `${gap > 0 ? "+" : gap < 0 ? "−" : ""}${num(Math.abs(gap))}`
            )
          )
        })
      )
    )
  )
