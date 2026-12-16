// What a rating is made of: each weighted metric, its share of the weight and the player's percentile on it.
// It fills the `pop` of a `StatTile`; the rating itself is a plain number, this is what keeps it from being a black box.
import type { Html } from "@effect/ui/html"
import { num, t } from "../i18n/index.ts"
import { PercentileCell } from "./Percentile.ts"
import "./RatingBreakdown.css"

export interface RatingPartRow {
  readonly key: string
  readonly label: string
  /** The share of the rating's weight, 0 to 1. */
  readonly share: number
  /** The player's percentile on the metric, null with not enough games. */
  readonly pct: number | null
}

export const RatingBreakdown = <M>(
  h: Html.H<M>,
  o: { readonly title: string; readonly text?: string; readonly rows: ReadonlyArray<RatingPartRow> }
) =>
  h.div.class("ui-rbreak").children(
    h.p.class("ui-rbreak-title").children(o.title),
    o.text !== undefined && h.p.class("ui-rbreak-text").children(o.text),
    h.div.class("ui-rbreak-head ui-overline").children(
      h.span.children(t("rating.metric")),
      h.span.children(t("rating.weight")),
      h.span.children(t("rating.percentile"))
    ),
    o.rows.map((r) =>
      h.div.key(r.key).class("ui-rbreak-row").children(
        h.span.class("ui-rbreak-label").children(r.label),
        h.span.class("ui-rbreak-weight mono").children(`${num(r.share * 100)}%`),
        PercentileCell(h, r.pct)
      )
    )
  )
