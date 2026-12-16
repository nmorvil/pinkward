// The showcase chart data: a single set of metrics (common `Series` format) feeding the radar,
// the pizza and the bar list, plus reference Mids for the swarm and the histogram.
import { t } from "../i18n/index.ts"
import type { Metric, Series, SwarmOptions, SwarmPoint } from "../ui/index.ts"
import type { ShareCardPlayer } from "../ui/ShareCard.ts"
import type { Player } from "./data.ts"

const id = (p: Player) => `${p.name}#${p.tag}`
const noise = (i: number, k: number) => (((i * 37 + k * 11) % 11) - 5) * 0.15

/** The metrics: their place in the player's percentiles (`pct`), their family, their reference bounds. */
const METRICS: ReadonlyArray<Omit<Metric, "value" | "pct"> & { readonly at: number | ((p: Player) => number) }> = [
  { metric: "cs10", label: t("kit.pct.cs10"), group: t("kit.overlay.earlyGame"), min: 62, max: 92, at: 0 },
  {
    metric: "gold10",
    label: t("kit.metric.gold10"),
    group: t("kit.overlay.earlyGame"),
    min: 3000,
    max: 3700,
    decimals: 0,
    at: 1
  },
  {
    metric: "xp10",
    label: t("kit.metric.xp10"),
    group: t("kit.overlay.earlyGame"),
    min: 3100,
    max: 3700,
    decimals: 0,
    at: 2
  },
  { metric: "dmg", label: t("kit.metric.dmg"), group: t("kit.overlay.combat"), min: 450, max: 900, decimals: 0, at: 4 },
  {
    metric: "kp",
    label: t("kit.metric.kp"),
    group: t("kit.overlay.combat"),
    min: 40,
    max: 80,
    decimals: 0,
    unit: t("kit.unit.percent"),
    at: 5
  },
  {
    metric: "fb",
    label: t("kit.pct.firstBlood"),
    neutral: true,
    group: t("kit.overlay.combat"),
    min: 15,
    max: 45,
    decimals: 0,
    unit: t("kit.unit.percent"),
    at: 3
  },
  { metric: "deaths", label: t("kit.pct.deaths"), group: t("kit.overlay.combat"), min: 2, max: 7, at: 6 },
  {
    metric: "drakes",
    label: t("kit.metric.drakes"),
    group: t("kit.group.objectives"),
    min: 0.4,
    max: 1.8,
    at: (p) => 40 + ((p.games * 7) % 55)
  },
  {
    metric: "towers",
    label: t("kit.metric.towers"),
    group: t("kit.group.objectives"),
    min: 0.8,
    max: 2.6,
    at: (p) => 30 + ((p.games * 5) % 60)
  },
  {
    metric: "heralds",
    label: t("kit.metric.heralds"),
    group: t("kit.group.objectives"),
    min: 0.1,
    max: 0.9,
    at: (p) => 10 + ((p.games * 3) % 40)
  },
  { metric: "vision", label: t("kit.metric.vision"), group: t("kit.pct.vision"), min: 0.8, max: 2.4, at: 7 },
  {
    metric: "wards",
    label: t("kit.metric.wards"),
    group: t("kit.pct.vision"),
    min: 4,
    max: 14,
    at: (p) => 55 + ((p.games * 11) % 40)
  }
]

/** A player's profile: the same format feeds all the metric charts. */
export const profile = (p: Player): Series => ({
  player: id(p),
  values: METRICS.map(({ at, ...m }): Metric => {
    const pct = typeof at === "number" ? p.pct[at] ?? null : at(p)
    return {
      ...m,
      pct,
      value: pct === null ? null : (m.min ?? 0) + ((m.max ?? 100) - (m.min ?? 0)) * (0.08 + 0.84 * (pct / 100))
    }
  })
})

/** A subset of metrics, in the requested order. */
export const subset = (s: Series, keys: ReadonlyArray<string>): Series => ({
  ...s,
  values: keys.map((k) => s.values.find((m) => m.metric === k)!)
})

export const RADAR8 = ["cs10", "gold10", "xp10", "fb", "dmg", "kp", "deaths", "vision"]
export const RADAR6 = ["cs10", "gold10", "dmg", "kp", "vision", "deaths"]

/** The reference players: Mids with all their data. */
export const midReference = (players: ReadonlyArray<Player>, n: number) =>
  players.filter((p) => p.role === "MID" && p.pct.every((v) => v !== null)).slice(0, n)

const swarm = (
  refs: ReadonlyArray<Player>,
  title: string,
  unit: string,
  at: (p: Player, i: number) => number,
  quantiles: ReadonlyArray<number>,
  decimals = 1
): SwarmOptions => {
  const raw = refs.map((p, i): SwarmPoint => ({ id: p.id, label: id(p), value: at(p, i), data: p.champs[0] }))
  const byValue = [...raw].sort((a, b) => a.value - b.value)
  const pickIds = quantiles.map((q) => byValue[Math.floor(q * (byValue.length - 1))]!.id)
  return { title, unit, decimals, points: raw.map((p) => (pickIds.includes(p.id) ? { ...p, highlight: true } : p)) }
}

/** CS at 10 min, 3 highlighted players. */
export const csSwarm = (refs: ReadonlyArray<Player>) =>
  swarm(refs, t("kit.swarm.csTitle"), t("kit.unit.cs"), (p, i) => 66 + (p.pct[0] ?? 0) * 0.27 + noise(i, 1), [
    0.93,
    0.5,
    0.12
  ])

/** Damage per minute, 150 players, 2 highlighted. */
export const damageSwarm = (refs: ReadonlyArray<Player>) =>
  swarm(
    refs,
    t("kit.swarm.dmgTitle"),
    t("kit.unit.perMin"),
    (p, i) => 480 + (p.pct[4] ?? 0) * 4.2 + noise(i, 2) * 8,
    [0.97, 0.4],
    0
  )

export const cardPlayer = (p: Player): ShareCardPlayer => ({
  name: p.name,
  tag: p.tag,
  role: p.role,
  tier: p.tier,
  ...(p.division === undefined ? {} : { division: p.division }),
  lp: p.lp,
  meta: t("kit.card.meta")
})
