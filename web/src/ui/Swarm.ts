// The swarm distribution: one metric, one point (a mark) per reference player, placed without overlap.
// Highlighted players are named and in white. The mark is swappable (`mark`: a circle with the initial
// by default, `dotMark`, or your own). On phone the drawing scrolls horizontally instead of shrinking.
import { Html } from "@effect/ui/html"
import { num, t } from "../i18n/index.ts"
import {
  AxisX,
  Chart,
  ChartFigure,
  clampX,
  fmtNum,
  type HoverApi,
  InitialMark,
  linear,
  type Mark,
  noHover,
  Seg,
  stackLevels,
  textSize,
  type Tip,
  tok,
  Txt
} from "./chart/index.ts"

export interface SwarmPoint {
  readonly id: string
  /** The Riot ID ("SilentFox#EUW"). */
  readonly label: string
  readonly value: number
  readonly highlight?: boolean
  /** What you want to keep of the player for your mark (a champion, a rank...). */
  readonly data?: unknown
}

export interface SwarmOptions {
  readonly points: ReadonlyArray<SwarmPoint>
  readonly title: string
  readonly unit?: string
  readonly decimals?: number
  /** A given value for the dashed line; otherwise the median of the points. */
  readonly median?: number
  /** A fixed x domain (0 to 100 for percentiles); otherwise the points' extent with a little margin. */
  readonly domain?: readonly [number, number]
  /** How to draw a player: `(h, at, datum, state) => element`. Default `InitialMark`; or `DotMark`, `ChampionMark`. */
  readonly mark?: Mark<SwarmPoint>
}

interface Placed {
  readonly i: number
  readonly x: number
  readonly dy: number
  readonly pct: number
}

const cache = new WeakMap<ReadonlyArray<SwarmPoint>, Map<number, ReadonlyArray<Placed>>>()

/** The swarm placement: each point nearest the central axis without touching earlier ones (highlighted first). */
const place = (points: ReadonlyArray<SwarmPoint>, x: (v: number) => number, r: number): ReadonlyArray<Placed> => {
  const byR = cache.get(points) ?? new Map<number, ReadonlyArray<Placed>>()
  cache.set(points, byR)
  const hit = byR.get(r)
  if (hit !== undefined) return hit
  const d = 2 * r + tok("--chart-gap")
  const rank = new Map(
    [...points.keys()].sort((a, b) => points[a]!.value - points[b]!.value).map((
      idx,
      k
    ) => [idx, (k / Math.max(1, points.length - 1)) * 100])
  )
  const order = [...points.keys()].sort((a, b) =>
    Number(points[b]!.highlight === true) - Number(points[a]!.highlight === true) || points[a]!.value - points[b]!.value
  )
  const placed: Array<Placed> = []
  for (const i of order) {
    const px = x(points[i]!.value)
    const taken = placed.filter((q) => Math.abs(q.x - px) < d).map((
      q
    ): [number, number] => [q.dy - Math.sqrt(d * d - (q.x - px) ** 2), q.dy + Math.sqrt(d * d - (q.x - px) ** 2)])
    const free = (dy: number) => taken.every(([a, b]) => dy <= a + 1e-6 || dy >= b - 1e-6)
    const dy = free(0)
      ? 0
      : taken.flatMap((t) => t).filter(free).reduce((m, c) => (Math.abs(c) < Math.abs(m) ? c : m), Infinity)
    placed.push({ i, x: px, dy, pct: rank.get(i)! })
  }
  byR.set(r, placed)
  return placed
}

const median = (vs: ReadonlyArray<number>) => {
  const s = [...vs].sort((a, b) => a - b)
  const m = Math.floor(s.length / 2)
  return s.length % 2 === 1 ? s[m]! : (s[m - 1]! + s[m]!) / 2
}

const geometry = (o: SwarmOptions) => {
  const W = tok("--chart-w")
  const pad = tok("--chart-pad")
  const mark = o.mark ?? InitialMark
  const r = tok("--chart-mark-r")
  const values = o.points.map((p) => p.value)
  const lo = values.length === 0 ? 0 : Math.min(...values)
  const hi = values.length === 0 ? 100 : Math.max(...values)
  const span = hi - lo || 1
  const x = linear(o.domain ?? [lo - span * 0.04, hi + span * 0.04], [pad, W - pad])
  const placed = place(o.points, x, r)
  const named = placed.filter((p) => o.points[p.i]!.highlight === true).sort((a, b) => a.x - b.x)
  const levels = stackLevels(named.map((p) => ({ x: p.x, text: o.points[p.i]!.label })))
  const lh = textSize() * 1.5
  const top = lh * (2 + Math.max(0, ...levels, 0))
  const half = Math.max(0, ...placed.map((p) => Math.abs(p.dy))) + r
  const axisY = top + 2 * half + r
  return {
    W,
    x,
    mark,
    r,
    placed,
    named,
    levels,
    lh,
    top,
    cy: top + half + r / 2,
    axisY,
    height: axisY + textSize() * 4
  }
}

export const swarmSvg = <M>(
  h: Html.H<M>,
  o: SwarmOptions,
  hover: HoverApi = noHover,
  placeIn?: { x: number; y: number; width: number; height: number }
) => {
  const g = geometry(o)
  const dec = o.decimals ?? 1
  const med = o.median ?? median(o.points.map((p) => p.value))
  const draw = (p: Placed) =>
    hover.bind(h.el("g").key(o.points[p.i]!.id), p.i).children(
      g.mark(h, { x: p.x, y: g.cy + p.dy }, o.points[p.i]!, {
        highlight: o.points[p.i]!.highlight === true,
        active: hover.active === p.i,
        size: g.r
      }) as never
    )
  return Chart(h, {
    width: g.W,
    height: g.height,
    hover,
    ...(placeIn === undefined ? {} : { place: placeIn }),
    label: t("chart.swarm", {
      title: o.title,
      n: num(o.points.length),
      median: `${fmtNum(med, dec)}${o.unit ?? ""}`,
      names: g.named.map((p) => `${o.points[p.i]!.label} ${fmtNum(o.points[p.i]!.value, dec)}`).join(", ")
    }),
    className: "swarm",
    children: [
      AxisX(h, {
        scale: g.x,
        y: g.axisY,
        gridTop: g.top,
        ...(o.unit === undefined ? {} : { unit: o.unit }),
        decimals: dec
      }),
      Seg(h, { x1: g.x(med), x2: g.x(med), y1: g.lh, y2: g.axisY, className: "dashed" }),
      Txt(h, {
        x: g.x(med),
        y: g.lh / 2,
        anchor: "middle",
        className: "note",
        children: t("chart.median", { value: fmtNum(med, dec) })
      }),
      g.placed.filter((p) => o.points[p.i]!.highlight !== true).map((p) => draw(p)),
      g.named.map((p, k) => {
        const ly = g.lh * (1.5 + g.levels[k]!)
        return [
          Seg(h, { x1: p.x, x2: p.x, y1: ly + g.lh / 3, y2: g.cy + p.dy - g.r, className: "leader" }),
          Txt(h, {
            x: clampX(p.x, o.points[p.i]!.label, g.W),
            y: ly,
            anchor: "middle",
            className: "strong",
            children: o.points[p.i]!.label
          })
        ]
      }),
      g.placed.filter((p) => o.points[p.i]!.highlight === true).map((p) => draw(p))
    ]
  })
}

export const swarmTip = (o: SwarmOptions, i: number): Tip | undefined => {
  const g = geometry(o)
  const p = g.placed.find((q) => q.i === i)
  const pt = o.points[i]
  return p === undefined || pt === undefined
    ? undefined
    : {
      x: p.x,
      y: g.cy + p.dy,
      title: pt.label,
      lines: [`${fmtNum(pt.value, o.decimals ?? 1)}${o.unit ?? ""}`],
      pct: p.pct
    }
}

export const SwarmChart = <M>(
  h: Html.H<M>,
  o: { readonly key?: string; readonly options: SwarmOptions; readonly caption?: string }
) => {
  const g = geometry(o.options)
  return ChartFigure(h, {
    ...(o.key === undefined ? {} : { key: o.key }),
    width: g.W,
    height: g.height,
    scroll: true,
    draw: (hh, hover) => swarmSvg(hh, o.options, hover),
    tip: (i) => swarmTip(o.options, i),
    ...(o.caption === undefined ? {} : { caption: o.caption })
  })
}
