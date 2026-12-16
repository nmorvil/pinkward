// The scales: linear (value to position), band (categories to rows), angle (index to angle).

export interface Linear {
  (v: number): number
  readonly domain: readonly [number, number]
  readonly range: readonly [number, number]
  /** Readable ticks: steps of 1, 2 or 5 times a power of 10. */
  ticks: (count?: number) => ReadonlyArray<number>
}

export const niceStep = (lo: number, hi: number, count: number) => {
  const raw = (hi - lo || 1) / count
  const mag = 10 ** Math.floor(Math.log10(raw))
  return [1, 2, 5, 10].map((m) => m * mag).find((s) => s >= raw)!
}

export const linear = (domain: readonly [number, number], range: readonly [number, number]): Linear => {
  const [d0, d1] = domain
  const [r0, r1] = range
  const f = (v: number) => r0 + ((v - d0) / (d1 - d0 || 1)) * (r1 - r0)
  const ticks = (count = 5) => {
    const step = niceStep(d0, d1, count)
    const out: Array<number> = []
    for (let v = Math.ceil(d0 / step) * step; v <= d1 + 1e-9; v += step) out.push(+v.toFixed(6))
    return out
  }
  return Object.assign(f, { domain, range, ticks })
}

export interface Band {
  /** The start of the key's band. */
  (key: string): number
  readonly size: number
  readonly step: number
}

/** One band per key, with a gap between them (`gap`, share of the step). */
export const band = (keys: ReadonlyArray<string>, range: readonly [number, number], gap = 0.25): Band => {
  const step = (range[1] - range[0]) / Math.max(1, keys.length)
  const size = step * (1 - gap)
  const index = new Map(keys.map((k, i) => [k, i]))
  return Object.assign((key: string) => range[0] + (index.get(key) ?? 0) * step + (step - size) / 2, { size, step })
}

/** The angle of the i-th of n axes, from the top, clockwise. */
export const angles = (n: number, start = -Math.PI / 2) => (i: number) => start + (i * 2 * Math.PI) / n

/** The counts of a series of values in `bins` equal classes over `domain` (typed columns accepted). */
export const histogram = (values: ArrayLike<number>, domain: readonly [number, number], bins: number) => {
  const width = (domain[1] - domain[0]) / bins
  const counts = Array.from({ length: bins }, () => 0)
  for (let i = 0; i < values.length; i++) {
    const v = values[i]!
    counts[Math.min(bins - 1, Math.max(0, Math.floor((v - domain[0]) / width)))]!++
  }
  return counts.map((count, i) => ({ from: domain[0] + i * width, to: domain[0] + (i + 1) * width, count }))
}

/** The share (0 to 100) of a value between `min` and `max`. */
export const share = (v: number, min: number, max: number) => ((v - min) / (max - min || 1)) * 100
