// Made-up but credible SoloQ data for the showcase: real champions, fictitious Riot IDs.
import type { TableRow } from "../ui/DataTable.ts"
import type { Role, Tier } from "../ui/Lol.ts"

export interface Champ {
  readonly id: number
  readonly name: string
}

export const POOLS: Record<Role, ReadonlyArray<Champ>> = {
  TOP: [
    { id: 266, name: "Aatrox" },
    { id: 164, name: "Camille" },
    { id: 24, name: "Jax" },
    { id: 58, name: "Renekton" },
    { id: 114, name: "Fiora" },
    { id: 887, name: "Gwen" },
    { id: 516, name: "Ornn" },
    { id: 897, name: "K'Sante" },
    { id: 875, name: "Sett" }
  ],
  JUNGLE: [
    { id: 64, name: "Lee Sin" },
    { id: 234, name: "Viego" },
    { id: 60, name: "Elise" },
    { id: 5, name: "Xin Zhao" },
    { id: 113, name: "Sejuani" },
    { id: 254, name: "Vi" },
    { id: 59, name: "Jarvan IV" },
    { id: 203, name: "Kindred" },
    { id: 76, name: "Nidalee" }
  ],
  MID: [
    { id: 103, name: "Ahri" },
    { id: 777, name: "Yone" },
    { id: 61, name: "Orianna" },
    { id: 134, name: "Syndra" },
    { id: 517, name: "Sylas" },
    { id: 268, name: "Azir" },
    { id: 112, name: "Viktor" },
    { id: 238, name: "Zed" },
    { id: 84, name: "Akali" }
  ],
  BOT: [
    { id: 222, name: "Jinx" },
    { id: 145, name: "Kai'Sa" },
    { id: 81, name: "Ezreal" },
    { id: 51, name: "Caitlyn" },
    { id: 236, name: "Lucian" },
    { id: 67, name: "Vayne" },
    { id: 119, name: "Draven" },
    { id: 202, name: "Jhin" },
    { id: 498, name: "Xayah" }
  ],
  SUPPORT: [
    { id: 412, name: "Thresh" },
    { id: 111, name: "Nautilus" },
    { id: 89, name: "Leona" },
    { id: 117, name: "Lulu" },
    { id: 43, name: "Karma" },
    { id: 12, name: "Alistar" },
    { id: 497, name: "Rakan" },
    { id: 555, name: "Pyke" },
    { id: 267, name: "Nami" }
  ]
}

export interface Player extends TableRow {
  readonly name: string
  readonly tag: string
  readonly role: Role
  readonly tier: Tier
  readonly division: 1 | 2 | 3 | 4 | undefined
  readonly lp: number
  /** A score for sorting by rank. */
  readonly rankScore: number
  readonly games: number
  readonly winrate: number
  readonly champs: ReadonlyArray<Champ>
  /** The 8 percentiles, in column order; `null`: not enough games. */
  readonly pct: ReadonlyArray<number | null>
  readonly k: number
  readonly d: number
  readonly a: number
  readonly kdaRatio: number
  readonly last: ReadonlyArray<boolean>
  readonly trend: ReadonlyArray<number>
}

const mulberry32 = (seed: number) => () => {
  seed |= 0
  seed = (seed + 0x6d2b79f5) | 0
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed)
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296
}

const ADJ = [
  "Silent",
  "Neon",
  "Frost",
  "Rogue",
  "Lunar",
  "Cobalt",
  "Velvet",
  "Hollow",
  "Static",
  "Amber",
  "Iron",
  "Pale",
  "Wild",
  "Quiet",
  "Sharp",
  "Late",
  "Lost",
  "Brisk",
  "Mono",
  "Ultra"
]
const NOUN = [
  "Fox",
  "Drake",
  "Wisp",
  "Raven",
  "Lynx",
  "Comet",
  "Warden",
  "Pilot",
  "Ember",
  "Atlas",
  "Mantis",
  "Sage",
  "Otter",
  "Falcon",
  "Nomad",
  "Pixel",
  "Jackal",
  "Heron",
  "Cinder",
  "Tide"
]
const TAGS = ["EUW", "EUW", "EUW", "1337", "LFT", "0420", "kr4", "5521", "EUW", "mid", "9999", "FR1"]

const TIERS: ReadonlyArray<{ tier: Tier; p: number }> = [
  { tier: "CHALLENGER", p: 0.03 },
  { tier: "GRANDMASTER", p: 0.06 },
  { tier: "MASTER", p: 0.14 },
  { tier: "DIAMOND", p: 0.6 },
  { tier: "EMERALD", p: 1 }
]
const TIER_BASE: Record<Tier, number> = {
  CHALLENGER: 9000,
  GRANDMASTER: 8000,
  MASTER: 7000,
  DIAMOND: 6000,
  EMERALD: 5000,
  PLATINUM: 4000,
  GOLD: 3000,
  SILVER: 2000,
  BRONZE: 1000,
  IRON: 0
}

const ROLE_LIST: ReadonlyArray<Role> = ["TOP", "JUNGLE", "MID", "BOT", "SUPPORT"]

/** The players, always the same for a given seed. */
export const makePlayers = (count: number, seed = 7): ReadonlyArray<Player> => {
  const rnd = mulberry32(seed)
  const normal = () => (rnd() + rnd() + rnd() + rnd() - 2) * 1.73
  const used = new Set<string>()
  const out: Array<Player> = []
  for (let i = 0; i < count; i++) {
    let name = `${ADJ[Math.floor(rnd() * ADJ.length)]}${NOUN[Math.floor(rnd() * NOUN.length)]}`
    if (used.has(name)) name += String(Math.floor(rnd() * 90) + 10)
    used.add(name)
    const role = ROLE_LIST[Math.floor(rnd() * 5)]!
    const r = rnd()
    const tier = TIERS.find((t) => r <= t.p)!.tier
    const top = tier === "CHALLENGER" || tier === "GRANDMASTER" || tier === "MASTER"
    const division = top ? undefined : ((Math.floor(rnd() * 4) + 1) as 1 | 2 | 3 | 4)
    const lp = tier === "CHALLENGER"
      ? 600 + Math.floor(rnd() * 800)
      : tier === "GRANDMASTER"
      ? 300 + Math.floor(rnd() * 400)
      : tier === "MASTER"
      ? Math.floor(rnd() * 300)
      : Math.floor(rnd() * 100)
    const rankScore = TIER_BASE[tier] + (division === undefined ? 0 : (5 - division) * 100) + lp
    const skill = normal() * 18 + 50 + (rankScore - 6000) / 400
    const games = 18 + Math.floor(rnd() * rnd() * 240)
    const metric = (spread: number) => {
      const v = skill + normal() * spread
      return Math.max(0, Math.min(100, v))
    }
    const lowSample = games < 24
    const pct = [14, 20, 20, 26, 18, 22, 24, 16].map((s) => (lowSample && rnd() < 0.6 ? null : metric(s)))
    const winrate = Math.max(38, Math.min(72, 50 + (skill - 50) * 0.18 + normal() * 3))
    const pool = POOLS[role]
    const start = Math.floor(rnd() * pool.length)
    const champs = [0, 1, 2].map((j) => pool[(start + j * 2) % pool.length]!)
    const k = Math.round((3 + rnd() * 6 + (skill - 50) / 25) * 10) / 10
    const d = Math.round((2.5 + rnd() * 4 - (skill - 50) / 40) * 10) / 10
    const a = Math.round((4 + rnd() * 8) * 10) / 10
    const kdaRatio = d === 0 ? k + a : (k + a) / d
    const last = Array.from({ length: 5 }, () => rnd() < winrate / 100)
    const trend = Array.from({ length: 12 }, (_, j) => Math.max(0, Math.min(100, skill + normal() * 6 + (j - 6) * 0.6)))
    out.push({
      id: `p${i}`,
      name,
      tag: TAGS[Math.floor(rnd() * TAGS.length)]!,
      role,
      tier,
      division,
      lp,
      rankScore,
      games,
      winrate,
      champs,
      pct,
      k,
      d,
      a,
      kdaRatio,
      last,
      trend
    })
  }
  return out
}

/** The reference players: their values for one metric, for the `Distribution`. */
export const referenceValues = (n: number, seed = 3): ReadonlyArray<number> => {
  const rnd = mulberry32(seed)
  return Array.from({ length: n }, () => 22 + (rnd() + rnd() + rnd() - 1.5) * 9)
}
