// Overlap-free label placement: labels on the same line are arranged on levels.
import { textWidth } from "./token.ts"

export interface LabelItem {
  readonly x: number
  readonly text: string
}

/** The level (0, 1, 2...) of each label: the first free spot, within `gap` of the previous one. */
export const stackLevels = (items: ReadonlyArray<LabelItem>, gap = 6) => {
  const ends: Array<number> = []
  return items.map((it) => {
    const w = textWidth(it.text)
    let level = ends.findIndex((end) => it.x - w / 2 > end + gap)
    if (level < 0) level = ends.length
    ends[level] = it.x + w / 2
    return level
  })
}

/** The x of a label centered on `x`, clamped into `[0, width]`. */
export const clampX = (x: number, text: string, width: number) => {
  const w = textWidth(text)
  return Math.min(width - w / 2, Math.max(w / 2, x))
}
