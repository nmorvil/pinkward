// Sample data for the two-dimensional charts: scatter points, death positions on the map, heatmap grids.
import { MAP_UNITS, type MapPoint } from "../ui/MapChart.ts"
import type { ScatterPoint } from "../ui/ScatterChart.ts"
import type { Player } from "./data.ts"

const mulberry = (seed: number) => () => {
  seed |= 0
  seed = (seed + 0x6d2b79f5) | 0
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed)
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296
}

/** Early CS against kill participation: two metrics a scout reads together. `pick` names the highlighted players. */
export const scatterPoints = (
  players: ReadonlyArray<Player>,
  highlightIds: ReadonlyArray<string>
): ReadonlyArray<ScatterPoint> =>
  players.map((p, i) => ({
    id: p.id,
    label: `${p.name}#${p.tag}`,
    x: 66 + (p.pct[0] ?? 0) * 0.27 + (((i * 37) % 11) - 5) * 0.2,
    y: 44 + (p.pct[5] ?? 0) * 0.3 + (((i * 53) % 9) - 4) * 0.6,
    ...(highlightIds.includes(p.id) ? { highlight: true } : {})
  }))

/** Deaths before 15 minutes: concentrated on the lanes and the river, not uniform. Game units, origin bottom left. */
export const deathPositions = (n: number, seed = 11): ReadonlyArray<MapPoint> => {
  const rnd = mulberry(seed)
  const gauss = () => (rnd() + rnd() + rnd() - 1.5) * 1.6
  const clamp = (v: number) => Math.min(MAP_UNITS - 400, Math.max(400, v))
  const u = MAP_UNITS
  return Array.from({ length: n }, (): MapPoint => {
    const r = rnd()
    if (r < 0.26) {
      // Mid lane: the diagonal from base to base.
      const t = 0.22 + rnd() * 0.56
      return { x: clamp(t * u + gauss() * 520), y: clamp(t * u + gauss() * 520) }
    }
    if (r < 0.44) {
      // Top lane: left edge, then top edge.
      return rnd() < 0.6
        ? { x: clamp(1500 + gauss() * 450), y: clamp(4500 + rnd() * 7800) }
        : { x: clamp(2800 + rnd() * 8600), y: clamp(u - 1500 + gauss() * 450) }
    }
    if (r < 0.66) {
      // Bot lane: bottom edge, then right edge.
      return rnd() < 0.6
        ? { x: clamp(4400 + rnd() * 8000), y: clamp(1500 + gauss() * 450) }
        : { x: clamp(u - 1500 + gauss() * 450), y: clamp(2800 + rnd() * 7600) }
    }
    if (r < 0.88) {
      // River: the anti-diagonal, with clusters at the dragon pit and at Baron.
      const spot = rnd()
      if (spot < 0.28) return { x: clamp(9900 + gauss() * 650), y: clamp(4400 + gauss() * 650) }
      if (spot < 0.5) return { x: clamp(4900 + gauss() * 650), y: clamp(10300 + gauss() * 650) }
      const t = 0.15 + rnd() * 0.7
      return { x: clamp(t * u + gauss() * 450), y: clamp((1 - t) * u + gauss() * 450) }
    }
    // Jungle: anywhere between the lanes.
    return { x: clamp(2500 + rnd() * (u - 5000)), y: clamp(2500 + rnd() * (u - 5000)) }
  })
}

/** Typical strengths and weaknesses of each role, per metric (CS, gold, XP, damage, KP, vision), added to the mean. */
const ROLE_BIAS: Record<string, ReadonlyArray<number>> = {
  TOP: [8, 4, 6, 10, -12, -8],
  JUNGLE: [-18, -6, 2, -4, 14, 10],
  MID: [10, 8, 10, 14, 2, -6],
  BOT: [16, 12, 8, 16, -6, -12],
  SUPPORT: [-26, -14, -8, -20, 16, 30]
}

/** Mean percentile by role and metric, from the players themselves, shifted by what each role is known for. */
export const roleMetricGrid = (
  players: ReadonlyArray<Player>,
  roles: ReadonlyArray<string>,
  metrics: ReadonlyArray<number>
) =>
  roles.map((role) =>
    metrics.map((m, k) => {
      const vs = players.filter((p) => p.role === role).map((p) => p.pct[m]).filter((v): v is number =>
        typeof v === "number"
      )
      return vs.length === 0
        ? null
        : Math.max(2, Math.min(98, vs.reduce((x, y) => x + y, 0) / vs.length + (ROLE_BIAS[role]?.[k] ?? 0)))
    })
  )

/** A player's percentile by minute and metric: a drift around the player's level. */
export const minuteGrid = (p: Player, minutes: number, metrics: ReadonlyArray<number>) =>
  Array.from({ length: minutes }, (_, mi) =>
    metrics.map((m, k) => {
      const base = p.pct[m] ?? 50
      return Math.max(
        0,
        Math.min(100, base + (mi - 2) * (k % 2 === 0 ? -6 : 5) + (((mi * 31 + k * 17) % 13) - 6) * 1.5)
      )
    }))
