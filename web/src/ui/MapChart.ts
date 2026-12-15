// Map of Summoner's Rift with game coordinates (x and y from 0 to about 15 000, origin at the bottom left).
// The chart is a stack of composable layers: `PointsLayer` (one mark per event, any `Mark`) and `DensityLayer`
// (hexagonal bins coloured on a sequential ramp). A layer is `{ draw, tip?, legend? }`: write your own the same way.
import type { Html } from "@effect/ui/html"
import { num, t } from "../i18n/index.ts"
import { hexbin, hexPoints, type XY } from "./chart/bin.ts"
import { Chart } from "./chart/frame.ts"
import { ChartFigure, type HoverApi, noHover, type Tip } from "./chart/hover.ts"
import { DotMark, type Mark, Poly } from "./chart/marks.ts"
import { Ramp, rampClass } from "./chart/ramp.ts"
import { tok } from "./chart/token.ts"
import "./chart/chart2.css"

/** The side of the playable map, in game units. */
export const MAP_UNITS = 14820

export interface MapPoint extends XY {
  readonly label?: string
  /** Anything a custom mark needs (a kill, a ward, a time). */
  readonly data?: unknown
}

export interface MapCtx<M> {
  readonly h: Html.H<M>
  /** Game coordinates to drawing coordinates (the y axis is flipped: the origin is at the bottom left). */
  readonly project: (p: XY) => readonly [number, number]
  readonly size: number
  readonly hover: HoverApi
}

export interface MapLayer {
  // oxlint-disable-next-line typescript/no-explicit-any
  readonly draw: (ctx: MapCtx<any>) => unknown
  readonly tip?: (index: number) => Tip | undefined
  // oxlint-disable-next-line typescript/no-explicit-any
  readonly legend?: (h: Html.H<any>) => unknown
}

/** One mark per point, hoverable. `mark` is `DotMark` by default. */
export const PointsLayer = (points: ReadonlyArray<MapPoint>, o: { readonly mark?: Mark<MapPoint> } = {}): MapLayer => ({
  draw: ({ h, project, hover }) =>
    points.map((p, i) => {
      const [x, y] = project(p)
      return hover
        .bind(h.el("g").key(`p${i}`), i)
        .children(
          (o.mark ?? DotMark)(h, { x, y }, p, {
            highlight: false,
            active: hover.active === i,
            size: tok("--chart-dot-r")
          }) as never
        )
    }),
  tip: (i) => {
    const p = points[i]
    return p === undefined
      ? undefined
      : { x: p.x, y: p.y, title: p.label ?? t("map.point"), lines: [t("map.coords", { x: num(p.x), y: num(p.y) })] }
  }
})

/** Density: hexagonal bins of the points, coloured on the `--density-*` ramp. */
export const DensityLayer = (points: ReadonlyArray<XY>): MapLayer => ({
  draw: ({ h, project }) => {
    const r = tok("--chart-hex-r")
    const bins = hexbin(points.map((p) => ({ x: project(p)[0], y: project(p)[1] })), r)
    const max = Math.max(1, ...bins.map((b) => b.count))
    return bins.map((b) =>
      Poly(h, { points: hexPoints(b.cx, b.cy, r * 0.96), className: `hex ${rampClass(b.count, max)}` }).key(
        `${b.cx}:${b.cy}`
      )
    )
  },
  legend: (h) => Ramp(h, { low: t("map.density.low"), high: t("map.density.high") })
})

const geometry = () => ({ size: tok("--chart-map-size") })

export const mapSvg = <M>(
  h: Html.H<M>,
  o: { readonly layers: ReadonlyArray<MapLayer>; readonly title: string },
  hover: HoverApi = noHover,
  place?: { x: number; y: number; width: number; height: number }
) => {
  const { size } = geometry()
  const project = (p: XY) => [(p.x / MAP_UNITS) * size, size - (p.y / MAP_UNITS) * size] as const
  const ctx: MapCtx<M> = { h, project, size, hover }
  return Chart(h, {
    width: size,
    height: size,
    hover,
    className: "map",
    ...(place === undefined ? {} : { place }),
    label: t("map.label", { title: o.title }),
    children: [
      h.el("image").attr("class", "ui-map-bg").attr("href", `${import.meta.env.BASE_URL}map/map11.webp`).attr(
        "width",
        String(size)
      ).attr("height", String(size)),
      h.el("rect").attr("class", "ui-map-frame").attr("width", String(size)).attr("height", String(size)),
      o.layers.map((l) => l.draw(ctx))
    ]
  })
}

export const MapChart = <M>(
  h: Html.H<M>,
  o: {
    readonly key?: string
    readonly layers: ReadonlyArray<MapLayer>
    readonly title: string
    readonly caption?: string
  }
) => {
  const { size } = geometry()
  const project = (p: XY) => [(p.x / MAP_UNITS) * size, size - (p.y / MAP_UNITS) * size] as const
  const tipLayer = o.layers.find((l) => l.tip !== undefined)
  const legends = o.layers.filter((l) => l.legend !== undefined)
  return ChartFigure(h, {
    ...(o.key === undefined ? {} : { key: o.key }),
    width: size,
    height: size,
    draw: (hh, hover) => mapSvg(hh, o, hover),
    tip: (i) => {
      const tip = tipLayer?.tip?.(i)
      if (tip === undefined) return undefined
      const [x, y] = project(tip)
      return { ...tip, x, y }
    },
    ...(o.caption === undefined ? {} : { caption: o.caption }),
    ...(legends.length === 0 ? {} : { legend: (hh: Html.H<any>) => legends.map((l) => l.legend!(hh)) })
  })
}
