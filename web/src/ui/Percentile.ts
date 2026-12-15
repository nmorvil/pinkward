// The percentile: Pinkward's visual core. The color comes from a single function, `pctTone`,
// and from `--pct-*` CSS variables: changing the scale means changing these two places.
import type { Html } from "@effect/ui/html"
import "./Percentile.css"
import { t } from "../i18n/index.ts"

const clampPct = (v: number) => Math.min(100, Math.max(0, v))

/** The shared percentile bar (cell and sheet): background, colored fill, optional scale marks. */
const PctTrack = <M>(h: Html.H<M>, value: number, size: "sm" | "md") =>
  h.span.class(`ui-ptrack ${size}`).attr("aria-hidden", "true").attr("style", `--fill:${clampPct(value)}%`).children(
    size === "md" && [20, 40, 60, 80].map((p) => h.b.key(String(p)).style({ left: `${p}%` }))
  )

/** The scale's 5 tones: 0-20, 20-40, 40-60, 60-80, 80-100. */
export type PctTone = 0 | 1 | 2 | 3 | 4

// `label` is read at render time (a getter), so it follows the language chosen at startup.
export const PCT_STEPS = [
  {
    tone: 0,
    from: 0,
    to: 20,
    get label() {
      return t("percentile.low")
    }
  },
  {
    tone: 1,
    from: 20,
    to: 40,
    get label() {
      return t("percentile.below")
    }
  },
  {
    tone: 2,
    from: 40,
    to: 60,
    get label() {
      return t("percentile.mid")
    }
  },
  {
    tone: 3,
    from: 60,
    to: 80,
    get label() {
      return t("percentile.good")
    }
  },
  {
    tone: 4,
    from: 80,
    to: 100,
    get label() {
      return t("percentile.elite")
    }
  }
] as const satisfies ReadonlyArray<{ tone: PctTone; from: number; to: number; label: string }>

/** A percentile's tone (0 to 100). Lower bounds go in the tier above (20 is orange). */
export const pctTone = (value: number): PctTone => {
  const v = Math.min(100, Math.max(0, value))
  return v >= 80 ? 4 : v >= 60 ? 3 : v >= 40 ? 2 : v >= 20 ? 1 : 0
}

/** A percentile's CSS color. */
export const pctColor = (value: number) => `var(--pct-${pctTone(value)})`

/** The tone class of a percentile; a metric with no good side (`neutral`) has its own, uncolored. */
export const toneClass = (value: number, neutral?: boolean) => `tone-${neutral === true ? "none" : pctTone(value)}`

/** A table cell: the number, then a colored mini bar. `null`: no data; `neutral`: no color (no good side). */
export const PercentileCell = <M>(h: Html.H<M>, value: number | null, neutral?: boolean) =>
  value === null
    ? h.span.class("ui-pct empty").children("–")
    : h.span.class(`ui-pct ${toneClass(value, neutral)}`).children(
      h.span.class("ui-pct-n").children(String(Math.round(value))),
      PctTrack(h, value, "sm")
    )

/** A wider bar for sheets, with its label and number. */
export const PercentileBar = <M>(
  h: Html.H<M>,
  o: {
    readonly label: string
    readonly value: number | null
    readonly detail?: string
    readonly note?: string
    readonly neutral?: boolean
  }
) =>
  h.div.class(o.value === null ? "ui-pbar empty" : `ui-pbar ${toneClass(o.value, o.neutral)}`)
    .attr("role", "meter")
    .attr("aria-label", o.label)
    .attr("aria-valuemin", "0")
    .attr("aria-valuemax", "100")
    .attr("aria-valuenow", o.value === null ? undefined : String(Math.round(o.value)))
    .children(
      h.div.class("ui-pbar-head").children(
        h.span.class("ui-pbar-label").children(o.label),
        o.detail !== undefined && h.span.class("ui-pbar-detail").children(o.detail),
        h.span.class("ui-pbar-n").children(o.value === null ? "–" : String(Math.round(o.value)))
      ),
      PctTrack(h, o.value ?? 0, "md"),
      o.note !== undefined && h.span.class("ui-pbar-note").children(o.note)
    )

/** The scale legend: five tiers, each with its color. */
export const PercentileLegend = <M>(h: Html.H<M>) =>
  h.div.class("ui-plegend").attr("role", "list").attr("aria-label", t("percentile.scale")).children(
    PCT_STEPS.map((s) =>
      h.span.key(String(s.tone)).class(`ui-plegend-step tone-${s.tone}`).attr("role", "listitem").children(
        h.i.attr("aria-hidden", "true"),
        h.span.class("mono").children(`${s.from}-${s.to}`),
        h.span.class("ui-plegend-label").children(s.label)
      )
    )
  )
