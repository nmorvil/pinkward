// Two-dimensional statistics: a least-squares line and hexagonal bins.
export interface XY {
  readonly x: number
  readonly y: number
}

/** The least-squares line through the points: `y = slope * x + intercept`. */
export const linearFit = (points: ReadonlyArray<XY>) => {
  const n = points.length
  const mx = points.reduce((s, p) => s + p.x, 0) / n
  const my = points.reduce((s, p) => s + p.y, 0) / n
  const sxx = points.reduce((s, p) => s + (p.x - mx) ** 2, 0)
  const slope = sxx === 0 ? 0 : points.reduce((s, p) => s + (p.x - mx) * (p.y - my), 0) / sxx
  return { slope, intercept: my - slope * mx }
}

export interface Hex {
  readonly cx: number
  readonly cy: number
  readonly count: number
}

/** Counts points in a pointy-top hexagonal grid of radius `r` (same units as the points). */
export const hexbin = (points: ReadonlyArray<XY>, r: number): ReadonlyArray<Hex> => {
  const bins = new Map<string, Hex>()
  const w = Math.sqrt(3) * r
  for (const p of points) {
    // Cube rounding of the fractional axial coordinates.
    const q = ((Math.sqrt(3) / 3) * p.x - (1 / 3) * p.y) / r
    const rr = ((2 / 3) * p.y) / r
    let x = Math.round(q)
    let z = Math.round(rr)
    const y = Math.round(-q - rr)
    const dx = Math.abs(x - q)
    const dy = Math.abs(y - (-q - rr))
    const dz = Math.abs(z - rr)
    if (dx > dy && dx > dz) x = -y - z
    else if (dy <= dz) z = -x - y
    const key = `${x},${z}`
    const cx = w * (x + z / 2)
    const cy = 1.5 * r * z
    const hit = bins.get(key)
    bins.set(key, { cx, cy, count: (hit?.count ?? 0) + 1 })
  }
  return [...bins.values()]
}

/** The six corners of a pointy-top hexagon, as an SVG `points` string. */
export const hexPoints = (cx: number, cy: number, r: number) =>
  Array.from({ length: 6 }, (_, i) => {
    const a = (Math.PI / 3) * i - Math.PI / 6
    return `${(cx + r * Math.cos(a)).toFixed(1)},${(cy + r * Math.sin(a)).toFixed(1)}`
  }).join(" ")

export const median = (values: ReadonlyArray<number>) => {
  const s = [...values].sort((a, b) => a - b)
  const m = Math.floor(s.length / 2)
  return s.length % 2 === 1 ? s[m]! : ((s[m - 1] ?? 0) + (s[m] ?? 0)) / 2
}
