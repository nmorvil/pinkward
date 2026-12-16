// What the home prototype asks and computes from the API and the watchlist: the queries of its blocks, the movers
// (rating over 7 days against 30 days) and the watched players ordered by what moved.
import { Effect } from "effect"
import type { Role } from "../ui/Lol.ts"
import type { ApiMetric, ApiPlayer, Catalog, PlayersPage, PlayersQuery, Resource } from "./api.ts"
import { players } from "./api.ts"
import { API_ROLE } from "./derive.ts"
import { type Changes, changesOf, type Watched, type Watchlist } from "./watch.ts"

/** The period of the leaders and the metric blocks. */
export const HOME_PERIOD = "30"
export const HOME_WEEK = "7"

const base = (period: string, limit: number, sort: string): PlayersQuery => ({
  period,
  role: "",
  q: "",
  tracked: false,
  champion: "",
  tier: "",
  lp_min: "",
  lp_max: "",
  sort,
  dir: "desc",
  limit,
  offset: 0
})

export const leadersQuery = (role: Role, rating: string, limit = 3): PlayersQuery => ({
  ...base(HOME_PERIOD, limit, rating === "" ? "lp" : `rating:${rating}`),
  role: API_ROLE[role]
})

export const metricLeadersQuery = (metric: string, limit = 3): PlayersQuery => base(HOME_PERIOD, limit, metric)

export const moversQuery = (period: string): PlayersQuery => base(period, 500, "lp")

export interface Mover {
  readonly player: ApiPlayer
  readonly delta: number
}

/** The players whose rating rose the most from the 30-day to the 7-day period. */
export const moversOf = (
  week: ReadonlyArray<ApiPlayer>,
  month: ReadonlyArray<ApiPlayer>,
  rating: string,
  limit = 5
): ReadonlyArray<Mover> => {
  const before = new Map(month.map((p) => [p.puuid, p]))
  return week.flatMap((p): ReadonlyArray<Mover> => {
    const old = before.get(p.puuid)
    const now = p.ratings?.[rating]
    const then = old?.ratings?.[rating]
    if (now === undefined || then === undefined) return []
    const delta = Math.round((now - then) * 10) / 10
    return delta > 0.05 ? [{ player: p, delta }] : []
  }).sort((a, b) => b.delta - a.delta || a.player.riot_id.localeCompare(b.player.riot_id)).slice(0, limit)
}

/** Prototype: the 7-day rating change is computed from two player lists. A global ranking needs an API sort. */
export const moversResource = (rating: string): Resource<ReadonlyArray<Mover>> => {
  const week = players(moversQuery(HOME_WEEK))
  const month = players(moversQuery(HOME_PERIOD))
  let last: { readonly parts: readonly [PlayersPage, PlayersPage]; readonly value: ReadonlyArray<Mover> } | undefined
  const build = (w: PlayersPage, m: PlayersPage) => {
    if (last !== undefined && last.parts[0] === w && last.parts[1] === m) return last.value
    const value = moversOf(w.players, m.players, rating)
    last = { parts: [w, m], value }
    return value
  }
  return {
    key: `${week.key} ${month.key}`,
    peek: () => {
      const w = week.peek()
      const m = month.peek()
      return w === undefined || m === undefined ? undefined : build(w, m)
    },
    fetch: Effect.map(Effect.all([week.fetch, month.fetch], { concurrency: "unbounded" }), ([w, m]) => build(w, m)),
    warm: Effect.asVoid(Effect.all([week.warm, month.warm], { concurrency: "unbounded" }))
  }
}

const HOME_METRICS = ["gold_diff_15", "fight_damage_per_min", "obj_presence", "vis_wards_per_min"] as const

/** Four featured metrics with a good side: the home prototype's preferred ones, else the first of the catalog. */
export const featuredHomeMetrics = (catalog: Catalog): ReadonlyArray<ApiMetric> => {
  const flagged = catalog.metrics.filter((m) => m.featured && m.direction !== "none")
  const picked = HOME_METRICS.flatMap((id) => flagged.filter((m) => m.metric === id))
  const more = flagged.filter((m) => !picked.includes(m)).slice(0, Math.max(0, HOME_METRICS.length - picked.length))
  return [...picked, ...more].slice(0, HOME_METRICS.length)
}

export const watchedQuery = (ids: string): PlayersQuery => ({
  ...base(HOME_PERIOD, 500, "lp"),
  ids
})

export interface WatchHomeRow {
  readonly watched: Watched
  /** Undefined: the API has no game of this player. */
  readonly player: ApiPlayer | undefined
  readonly changes: Changes | undefined
}

/** The watched players ordered by how much moved since the previous visit. */
export const watchHomeRows = (
  list: Watchlist,
  players: ReadonlyArray<ApiPlayer>,
  rating: string,
  keep: (metric: string) => boolean
): ReadonlyArray<WatchHomeRow> => {
  const by = new Map(players.map((p) => [p.puuid, p]))
  const rows = list.map((w): WatchHomeRow => {
    const p = by.get(w.puuid)
    return { watched: w, player: p, changes: p === undefined ? undefined : changesOf(w, p, rating, keep) }
  })
  const score = (r: WatchHomeRow) => {
    if (r.player === undefined || r.changes === undefined) return -1
    const c = r.changes
    if (c.fresh) return 0.01
    const moves = c.moves[0] === undefined ? 0 : Math.abs(c.moves[0].after - c.moves[0].before)
    return Math.abs(c.lp ?? 0) * 0.1 + Math.abs(c.rating ?? 0) * 5 + c.games * 0.4 + moves * 0.5 + 0.1
  }
  return [...rows].sort((a, b) => score(b) - score(a))
}
