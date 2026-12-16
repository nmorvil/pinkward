// The ranked LP curve: the continuous ladder over time, a mark at each tier change.
import type { Html } from "@effect/ui/html"
import { date, num, t } from "../i18n/index.ts"
import {
  Chart,
  ChartFigure,
  clampX,
  Dot,
  type HoverApi,
  Line,
  linear,
  noHover,
  Seg,
  stackLevels,
  textSize,
  textWidth,
  type Tip,
  tok,
  Txt
} from "./chart/index.ts"
import type { Tier } from "./Lol.ts"
import { rankLabel } from "./Lol.ts"
import "./LpCurve.css"

export interface LpPoint {
  /** When the state was first read, epoch milliseconds. */
  readonly at: number
  /** The last reading still showing the state, epoch milliseconds. */
  readonly seenUntil: number
  /** Continuous scale: 400 per tier and 100 per division up to Diamond, Master 0 LP at 2800. */
  readonly ladder: number
  readonly tier: string
  readonly rank: string | null
  readonly lp: number
  readonly wins?: number
  readonly losses?: number
}

const TIERS: ReadonlyArray<Tier> = [
  "CHALLENGER",
  "GRANDMASTER",
  "MASTER",
  "DIAMOND",
  "EMERALD",
  "PLATINUM",
  "GOLD",
  "SILVER",
  "BRONZE",
  "IRON"
]
const asTier = (s: string): Tier => TIERS.find((x) => x === s) ?? "MASTER"
const divisionOf = (rank: string | null): 1 | 2 | 3 | 4 | undefined =>
  rank === "I" ? 1 : rank === "II" ? 2 : rank === "III" ? 3 : rank === "IV" ? 4 : undefined

const rankText = (p: LpPoint) => rankLabel(asTier(p.tier), divisionOf(p.rank))

/** A ladder value as a short rank label: "D1" below Master, the LP above it. */
const ladderLabel = (v: number) => {
  if (v >= 2800) return t("rank.lp", { lp: num(Math.round(v - 2800)) })
  const step = Math.max(0, Math.floor(v / 100))
  const tier = ["I", "B", "S", "G", "P", "E", "D"][Math.min(6, Math.floor(step / 4))]!
  return `${tier}${4 - (step % 4)}`
}

const shortDate = (ms: number) => date(new Date(ms), { day: "numeric", month: "short" })
const tipDate = (ms: number) =>
  date(new Date(ms), { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" })

const geo = (o: { readonly points: ReadonlyArray<LpPoint>; readonly since?: number }) => {
  const W = tok("--chart-lp-w")
  const H = tok("--chart-lp-h")
  const ts = textSize()
  const sm = textSize("--chart-text-sm")
  const gap = tok("--chart-gap")
  const pts = o.points
  const first = pts[0]!
  const last = pts[pts.length - 1]!
  const start = o.since === undefined ? first.at : Math.max(first.at, o.since)
  const end = Math.max(last.seenUntil, last.at, start + 1)
  const lo = Math.min(...pts.map((p) => p.ladder))
  const hi = Math.max(...pts.map((p) => p.ladder))
  const pad = lo === hi ? (lo === 0 ? 50 : Math.max(25, Math.abs(lo) * 0.02)) : Math.max(20, (hi - lo) * 0.12)
  const yDomain: readonly [number, number] = [lo === hi && lo === 0 ? 0 : Math.max(0, lo - pad), hi + pad]
  const top = ts * 2.2
  const base = H - sm * 2.6 - gap * 2
  const y = linear(yDomain, [base, top])
  const yTicks = y.ticks(5)
  const left = Math.max(
    tok("--chart-pad") * 0.85,
    ...yTicks.map((v) => textWidth(ladderLabel(v)) + gap * 3)
  )
  const right = gap * 4 + 4
  const x = linear([start, end], [left, W - right])
  const points = pts.map((p) => ({ p, x: x(Math.max(p.at, start)), y: y(p.ladder) }))
  const line = last.seenUntil > last.at
    ? [...points, { p: last, x: x(last.seenUntil), y: y(last.ladder) }]
    : points
  const transitions = points.flatMap((q, i) =>
    i > 0 && q.p.tier !== points[i - 1]!.p.tier ? [{ ...q, text: rankText(q.p) }] : []
  )
  const levels = stackLevels(transitions.map((q) => ({ x: q.x, text: q.text })), gap * 2)
  return { W, H, ts, sm, gap, start, end, x, y, yTicks, left, right, top, base, points, line, transitions, levels }
}

const drawCurve = <M>(
  h: Html.H<M>,
  o: { readonly points: ReadonlyArray<LpPoint>; readonly since?: number; readonly key?: string },
  hover: HoverApi = noHover
) => {
  const g = geo(o)
  const last = g.points[g.points.length - 1]!
  const linePts = g.line.map((q) => [q.x, q.y] as const)
  const xTicks = g.end - g.start > 1
    ? [g.start, (g.start + g.end) / 2, g.end]
    : [g.start]
  const dateOpts: Intl.DateTimeFormatOptions = g.end - g.start < 86_400_000
    ? { hour: "2-digit", minute: "2-digit" }
    : { day: "numeric", month: "short" }
  const xText = (ms: number) => date(new Date(ms), dateOpts)
  return Chart(h, {
    width: g.W,
    height: g.H,
    hover,
    className: "lp",
    label: t("chart.lp", {
      net: `${g.points[g.points.length - 1]!.p.ladder - g.points[0]!.p.ladder >= 0 ? "+" : ""}${
        num(g.points[g.points.length - 1]!.p.ladder - g.points[0]!.p.ladder)
      }`,
      from: shortDate(g.points[0]!.p.at),
      to: shortDate(g.points[g.points.length - 1]!.p.at),
      peak: t("chart.lp.point", {
        rank: rankText(g.points.reduce((a, b) => (b.p.ladder > a.p.ladder ? b : a), g.points[0]!).p),
        lp: num(g.points.reduce((a, b) => (b.p.ladder > a.p.ladder ? b : a), g.points[0]!).p.lp)
      })
    }),
    children: [
      g.yTicks.map((v) =>
        Seg(h, { x1: g.left, x2: g.W - g.right, y1: g.y(v), y2: g.y(v), className: "grid" }).key(`gy${v}`)
      ),
      g.yTicks.map((v) =>
        Txt(h, {
          x: g.left - g.gap * 3,
          y: g.y(v),
          anchor: "end",
          className: "tick",
          children: ladderLabel(v)
        }).key(`yl${v}`)
      ),
      g.transitions.map((q, i) =>
        q.x < g.W - g.right - 1
          ? Seg(h, { x1: q.x, x2: q.x, y1: g.top, y2: g.base, className: "tier" }).key(`gt${i}`)
          : false
      ),
      Seg(h, { x1: g.left, x2: g.W - g.right, y1: g.base, y2: g.base, className: "axis" }),
      Txt(h, {
        x: g.x(xTicks[0]!),
        y: g.base + g.sm * 1.6,
        anchor: "start",
        className: "tick",
        children: xText(xTicks[0]!)
      }).key("x0"),
      ...(xTicks.length === 3
        ? [
          Txt(h, {
            x: g.x(xTicks[1]!),
            y: g.base + g.sm * 1.6,
            anchor: "middle",
            className: "tick",
            children: xText(xTicks[1]!)
          }).key("x1"),
          Txt(h, {
            x: g.x(xTicks[2]!),
            y: g.base + g.sm * 1.6,
            anchor: "end",
            className: "tick",
            children: xText(xTicks[2]!)
          }).key("x2")
        ]
        : []),
      Line(h, { points: linePts, className: "lp" }),
      g.points.map((q, i) =>
        Dot(h, {
          x: q.x,
          y: q.y,
          radius: g.gap * 0.75,
          className: "curve-dot"
        }).key(`d${i}`)
      ),
      g.transitions.map((q, i) =>
        Dot(h, { x: q.x, y: q.y, radius: tok("--chart-dot-r") * 0.8, className: "hi" }).key(`td${i}`)
      ),
      last !== undefined && Dot(h, { x: last.x, y: last.y, className: "me" }).key("last"),
      g.transitions.map((q, i) => {
        const edge = g.W - g.right
        const right = q.x + textWidth(q.text) / 2 > edge
        return Txt(h, {
          x: right ? q.x - g.gap * 2 : clampX(q.x, q.text, g.W),
          y: Math.max(g.sm, q.y - g.ts * 1.4 - g.levels[i]! * g.sm * 1.35),
          anchor: right ? "end" : "middle",
          className: "strong small tier-label",
          children: q.text
        }).key(`tl${i}`)
      }),
      hover.active >= 0 && g.points[hover.active] !== undefined &&
      Dot(h, {
        x: g.points[hover.active]!.x,
        y: g.points[hover.active]!.y,
        size: "hi",
        className: "me"
      }).key("active"),
      g.points.map((q, i) => {
        const xl = i === 0 ? g.left : (g.points[i - 1]!.x + q.x) / 2
        const xr = i === g.points.length - 1 ? g.W - g.right : (q.x + g.points[i + 1]!.x) / 2
        return hover.bind(
          h.el("rect").key(`hit${i}`).attr("class", "ui-hit").attr("x", xl.toFixed(1)).attr("y", g.top.toFixed(1))
            .attr("width", Math.max(0, xr - xl).toFixed(1)).attr("height", Math.max(0, g.base - g.top).toFixed(1)),
          i
        )
      })
    ]
  })
}

export const LpCurve = <M>(
  h: Html.H<M>,
  o: {
    readonly points: ReadonlyArray<LpPoint>
    readonly since?: number
    readonly key?: string
    readonly caption?: string
  }
) => {
  const g = geo(o)
  const tip = (i: number): Tip => {
    const q = g.points[i]
    if (q === undefined) return { x: 0, y: 0, title: "" }
    return {
      x: Math.min(Math.max(q.x, g.W * 0.25), g.W * 0.75),
      y: q.y,
      title: tipDate(q.p.at),
      lines: [
        t("chart.lp.point", { rank: rankText(q.p), lp: num(q.p.lp) }),
        ...(q.p.wins !== undefined && q.p.losses !== undefined
          ? [t("chart.lp.record", { wins: num(q.p.wins), losses: num(q.p.losses) })]
          : [])
      ]
    }
  }
  return ChartFigure(h, {
    ...(o.key === undefined ? {} : { key: o.key }),
    width: g.W,
    height: g.H,
    draw: (hh, hover) => drawCurve(hh, o, hover),
    tip,
    ...(o.caption === undefined ? {} : { caption: o.caption })
  })
}

export const lpCurveSvg = drawCurve
