// Polar geometry: a point, a slice (sector), a polygon, a ring.
export interface Center {
  readonly cx: number
  readonly cy: number
}

export const f = (n: number) => n.toFixed(1)

/** The point at angle `a` (radians) and radius `r`. */
export const at = (c: Center, a: number, r: number) => [c.cx + Math.cos(a) * r, c.cy + Math.sin(a) * r] as const

export const points = (list: ReadonlyArray<readonly [number, number]>) =>
  list.map(([x, y]) => `${f(x)},${f(y)}`).join(" ")

/** The polygon through one radius per axis: `radius(i)` for axis i of `n`. */
export const polygon = (c: Center, n: number, angle: (i: number) => number, radius: (i: number) => number) =>
  points(Array.from({ length: n }, (_, i) => at(c, angle(i), radius(i))))

/** A slice: from the center (or `inner`) to `r`, between two angles. */
export const sector = (c: Center, a0: number, a1: number, r: number, inner = 0) => {
  const [x0, y0] = at(c, a0, r)
  const [x1, y1] = at(c, a1, r)
  const large = a1 - a0 > Math.PI ? 1 : 0
  if (inner <= 0) return `M${f(c.cx)} ${f(c.cy)}L${f(x0)} ${f(y0)}A${f(r)} ${f(r)} 0 ${large} 1 ${f(x1)} ${f(y1)}Z`
  const [x2, y2] = at(c, a1, inner)
  const [x3, y3] = at(c, a0, inner)
  return `M${f(x0)} ${f(y0)}A${f(r)} ${f(r)} 0 ${large} 1 ${f(x1)} ${f(y1)}L${f(x2)} ${f(y2)}A${f(inner)} ${
    f(inner)
  } 0 ${large} 0 ${f(x3)} ${f(y3)}Z`
}

/** A circular arc from `a0` to `a1` (clockwise, or reversed if `reverse`), to lay text on. */
export const arc = (c: Center, a0: number, a1: number, r: number, reverse = false) => {
  const [x0, y0] = at(c, reverse ? a1 : a0, r)
  const [x1, y1] = at(c, reverse ? a0 : a1, r)
  return `M${f(x0)} ${f(y0)}A${f(r)} ${f(r)} 0 ${a1 - a0 > Math.PI ? 1 : 0} ${reverse ? 0 : 1} ${f(x1)} ${f(y1)}`
}

/** The anchor of text placed around a circle at angle `a`: always upright. */
export const anchorAt = (a: number) => {
  const cos = Math.cos(a)
  return {
    anchor: Math.abs(cos) < 0.25 ? "middle" : cos > 0 ? "start" : "end",
    side: Math.abs(cos) < 0.25 ? (Math.sin(a) < 0 ? -1 : 1) : 0
  } as const
}
