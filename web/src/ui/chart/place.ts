// Label placement in two dimensions: each label takes the first free spot around its anchor.
export interface Box {
  readonly x: number
  readonly y: number
  readonly w: number
  readonly h: number
}

const overlaps = (a: Box, b: Box, gap: number) =>
  a.x < b.x + b.w + gap && b.x < a.x + a.w + gap && a.y < b.y + b.h + gap && b.y < a.y + a.h + gap

export interface Anchored {
  /** The point the label belongs to. */
  readonly x: number
  readonly y: number
  readonly w: number
  readonly h: number
}

/**
 * Places each label to the right, left, above or below its anchor (in that order, then diagonals), skipping spots
 * that touch an earlier label, an `obstacle` or leave `bounds`. `offset` is the distance to the anchor.
 */
export const placeLabels = (
  items: ReadonlyArray<Anchored>,
  o: { readonly bounds: Box; readonly offset: number; readonly gap?: number; readonly obstacles?: ReadonlyArray<Box> }
) => {
  const taken: Array<Box> = [...(o.obstacles ?? [])]
  const gap = o.gap ?? 2
  return items.map(({ x, y, w, h }) => {
    const d = o.offset
    const spots: ReadonlyArray<Box> = [
      { x: x + d, y: y - h / 2, w, h },
      { x: x - d - w, y: y - h / 2, w, h },
      { x: x - w / 2, y: y - d - h, w, h },
      { x: x - w / 2, y: y + d, w, h },
      { x: x + d, y: y - d - h, w, h },
      { x: x - d - w, y: y - d - h, w, h },
      { x: x + d, y: y + d, w, h },
      { x: x - d - w, y: y + d, w, h }
    ]
    const inside = (b: Box) =>
      b.x >= o.bounds.x && b.y >= o.bounds.y && b.x + b.w <= o.bounds.x + o.bounds.w &&
      b.y + b.h <= o.bounds.y + o.bounds.h
    const spot = spots.find((b) => inside(b) && taken.every((t) => !overlaps(b, t, gap))) ?? spots[0]!
    taken.push(spot)
    return {
      ...spot,
      anchor: spot.x >= x ? ("start" as const) : spot.x + spot.w <= x ? ("end" as const) : ("middle" as const)
    }
  })
}
