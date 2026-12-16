// The common data format of the metric charts: a dataset goes from a radar to a pizza or to a
// bar list by changing one line.
import { fmtNum } from "./axis.ts"

/** A player's metric: its raw value, its percentile against the reference, its unit, its family. */
export interface Metric {
  readonly metric: string
  readonly label: string
  /** The full name when `label` is an abbreviation (tooltip). */
  readonly full?: string
  /** The raw value (per game); `null`: not enough games. */
  readonly value: number | null
  /** The percentile (0 to 100); `null`: no data. */
  readonly pct: number | null
  readonly unit?: string
  readonly decimals?: number
  readonly group?: string
  /** No good side (`direction: none`): drawn without the percentile colors. */
  readonly neutral?: boolean
  /** The reference bounds: an axis scale in raw values. */
  readonly min?: number
  readonly max?: number
}

/** A player's metrics. Two series of the same metrics, in the same order, can be compared. */
export interface Series {
  readonly player: string
  readonly values: ReadonlyArray<Metric>
}

/** The formatted raw value ("84,2", "68 %"). */
export const fmtValue = (m: Metric) => (m.value === null ? "–" : `${fmtNum(m.value, m.decimals ?? 1)}${m.unit ?? ""}`)

/** The metrics sorted by descending percentile (missing ones last). */
export const byPct = (values: ReadonlyArray<Metric>) => [...values].sort((a, b) => (b.pct ?? -1) - (a.pct ?? -1))

/** The metric families, in order of appearance. */
export const groupsOf = (values: ReadonlyArray<Metric>) => [...new Set(values.map((m) => m.group ?? ""))]
