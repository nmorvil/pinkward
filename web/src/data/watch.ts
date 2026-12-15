// The watchlist: the players a scout marks, kept in this browser (localStorage), and what was seen of them, so that
// the "Watchlist" screen tells what moved since the last visit. No account: a club shares a list as a file
// (`exportText`, `importText`). Pure functions, and `WatchStore`, the service that keeps the list in the browser.
import { Context, Effect, Layer } from "effect"
import type { ApiPlayer } from "./api.ts"

/** What a player looked like at one moment, over the longest period (games keep adding up there). */
export interface Seen {
  /** Epoch ms. */
  readonly at: number
  readonly games: number
  readonly tier: string | null
  readonly rank: string | null
  readonly lp: number | null
  readonly role: string | null
  /** The rating shown (`ratingName`), main role, all champions. */
  readonly ratingName: string
  readonly rating: number | null
  readonly percentiles: Readonly<Record<string, number>>
}

export interface Watched {
  readonly puuid: string
  /** The Riot ID when marked: shown while the player has no game in the API. */
  readonly riot_id: string
  /** Epoch ms. */
  readonly added: number
  /** What the changes are measured from: what was shown at the previous visit. */
  readonly seen?: Seen
  /** The latest values shown: they become `seen` when a new visit starts. */
  readonly last?: Seen
}

/** Oldest first. */
export type Watchlist = ReadonlyArray<Watched>

const KEY = "pinkward.watchlist"
const VERSION = 1
/** A visit ends after this long without looking at the watchlist: the next one measures from what it showed. */
const VISIT_GAP = 30 * 60 * 1000

const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === "object" && x !== null
const numOf = (x: unknown): number | null => typeof x === "number" && Number.isFinite(x) ? x : null
const strOf = (x: unknown): string | null => typeof x === "string" ? x : null

const asSeen = (x: unknown): Seen | undefined => {
  if (!isRecord(x)) return undefined
  const at = numOf(x["at"])
  const games = numOf(x["games"])
  const percentiles = x["percentiles"]
  if (at === null || games === null || !isRecord(percentiles)) return undefined
  const values: Record<string, number> = {}
  for (const [metric, v] of Object.entries(percentiles)) {
    const n = numOf(v)
    if (n !== null) values[metric] = n
  }
  return {
    at,
    games,
    tier: strOf(x["tier"]),
    rank: strOf(x["rank"]),
    lp: numOf(x["lp"]),
    role: strOf(x["role"]),
    ratingName: typeof x["ratingName"] === "string" ? x["ratingName"] : "",
    rating: numOf(x["rating"]),
    percentiles: values
  }
}

const asEntry = (x: unknown): Watched | undefined => {
  if (!isRecord(x) || typeof x["puuid"] !== "string" || x["puuid"] === "") return undefined
  const seen = asSeen(x["seen"])
  const last = asSeen(x["last"])
  return {
    puuid: x["puuid"],
    riot_id: typeof x["riot_id"] === "string" ? x["riot_id"] : "",
    added: typeof x["added"] === "number" ? x["added"] : Date.now(),
    ...(seen === undefined ? {} : { seen }),
    ...(last === undefined ? {} : { last })
  }
}

const parse = (text: string): Watchlist | undefined => {
  try {
    const raw: unknown = JSON.parse(text)
    if (!isRecord(raw) || raw["pinkward"] !== "watchlist" || !Array.isArray(raw["players"])) return undefined
    return raw["players"].flatMap((p) => asEntry(p) ?? [])
  } catch {
    return undefined
  }
}

const file = (list: Watchlist, keep: (w: Watched) => Watched) =>
  JSON.stringify({ pinkward: "watchlist", version: VERSION, players: list.map(keep) })

/** Where the list is kept. */
export class WatchStore extends Context.Service<WatchStore, {
  /** The list kept (empty when there is none, or the storage is off). */
  readonly read: Effect.Effect<Watchlist>
  readonly write: (list: Watchlist) => Effect.Effect<void>
}>()("pinkward/WatchStore") {}

/** The list in this browser's `localStorage`. */
export const WatchStoreLive = Layer.succeed(WatchStore, {
  read: Effect.sync(() => {
    try {
      return parse(localStorage.getItem(KEY) ?? "") ?? []
    } catch {
      return []
    }
  }),
  write: (list) =>
    Effect.sync(() => {
      try {
        localStorage.setItem(KEY, file(list, (w) => w))
      } catch {
        // Storage full or off (private browsing): the list lives as long as the page.
      }
    })
})

/** A new visit (the app opens long after the list was last looked at): the changes are measured from then. */
export const startVisit = (list: Watchlist, now: number): Watchlist =>
  list.some((w) => w.last !== undefined && now - w.last.at > VISIT_GAP)
    ? list.map((w) => (w.last !== undefined && now - w.last.at > VISIT_GAP ? { ...w, seen: w.last } : w))
    : list

export const isWatched = (list: Watchlist, puuid: string) => list.some((w) => w.puuid === puuid)

export const toggle = (list: Watchlist, puuid: string, riotId: string, now: number): Watchlist =>
  isWatched(list, puuid)
    ? list.filter((w) => w.puuid !== puuid)
    : [...list, { puuid, riot_id: riotId, added: now }]

/** The puuids in a stable order: the address of the request, whatever the order they were marked in. */
export const idsOf = (list: Watchlist) => list.map((w) => w.puuid).sort().join(",")

const seenOf = (p: ApiPlayer, rating: string, at: number): Seen => ({
  at,
  games: p.games,
  tier: p.tier,
  rank: p.rank,
  lp: p.league_points,
  role: p.main_role,
  ratingName: rating,
  rating: p.ratings?.[rating] ?? null,
  percentiles: p.percentiles
})

const sameAs = (a: Seen | undefined, b: Seen) =>
  a !== undefined && a.games === b.games && a.tier === b.tier && a.rank === b.rank && a.lp === b.lp &&
  a.role === b.role && a.ratingName === b.ratingName && a.rating === b.rating &&
  JSON.stringify(a.percentiles) === JSON.stringify(b.percentiles)

/** The list with what the screen shows now as `last`; the same list when nothing changed (nothing to write). */
export const observe = (list: Watchlist, players: ReadonlyArray<ApiPlayer>, rating: string, now: number) => {
  const by = new Map(players.map((p) => [p.puuid, p]))
  let changed = false
  const next = list.map((w) => {
    const p = by.get(w.puuid)
    if (p === undefined) return w
    const s = seenOf(p, rating, now)
    // The Riot ID can change: the list keeps the latest.
    if (sameAs(w.last, s) && w.riot_id === p.riot_id) return w
    changed = true
    return { ...w, riot_id: p.riot_id, last: s }
  })
  return changed ? next : list
}

/** Everything shown counts as seen: the changes start again from now. */
export const markSeen = (list: Watchlist): Watchlist =>
  list.map((w) => (w.last === undefined ? w : { ...w, seen: w.last }))

/** When the changes are measured from: the oldest `seen` (undefined: nothing seen yet). */
export const seenSince = (list: Watchlist) =>
  list.reduce<number | undefined>((t, w) => (w.seen === undefined ? t : Math.min(t ?? Infinity, w.seen.at)), undefined)

/** The file a scout gives to the club: who, and since when; not what this browser has seen. */
export const exportText = (list: Watchlist) =>
  file(list, (w) => ({ puuid: w.puuid, riot_id: w.riot_id, added: w.added }))

/** The list with the players of a file it lacks (undefined: not a watchlist file), and how many were added. */
export const importText = (
  list: Watchlist,
  text: string
): { readonly list: Watchlist; readonly added: number } | undefined => {
  const incoming = parse(text)
  if (incoming === undefined) return undefined
  const have = new Set(list.map((w) => w.puuid))
  const fresh = incoming.flatMap((w) => {
    if (have.has(w.puuid)) return []
    have.add(w.puuid)
    return [{ puuid: w.puuid, riot_id: w.riot_id, added: w.added }]
  })
  return { list: fresh.length === 0 ? list : [...list, ...fresh], added: fresh.length }
}

// ---- What moved ---------------------------------------------------------------------------------

const LADDER = ["IRON", "BRONZE", "SILVER", "GOLD", "PLATINUM", "EMERALD", "DIAMOND"]
const DIVISIONS: Record<string, number> = { IV: 0, III: 1, II: 2, I: 3 }

/** The rank as one number of LP: 100 per division below Master, then Master, Grandmaster and Challenger share theirs. */
export const ladderLp = (tier: string | null, rank: string | null, lp: number | null): number | null => {
  if (tier === null || lp === null) return null
  const below = LADDER.indexOf(tier)
  if (below >= 0) return below * 400 + (DIVISIONS[rank ?? "IV"] ?? 0) * 100 + lp
  return ["MASTER", "GRANDMASTER", "CHALLENGER"].includes(tier) ? LADDER.length * 400 + lp : null
}

/** A percentile that moved: its metric and the change, in points. */
export interface Move {
  readonly metric: string
  readonly before: number
  readonly after: number
}

export interface Changes {
  /** Nothing seen yet: the player was marked since the last visit. */
  readonly fresh: boolean
  readonly games: number
  readonly lp: number | null
  readonly rating: number | null
  /** The main role is another one: the percentiles are not compared. */
  readonly roleFrom: string | null
  /** The percentiles that moved the most, at least `MOVE_MIN` points, largest first. */
  readonly moves: ReadonlyArray<Move>
}

/** Below this, a percentile that moved is noise. */
const MOVE_MIN = 3
const MOVES = 3

export const changesOf = (w: Watched, p: ApiPlayer, rating: string, keep: (metric: string) => boolean): Changes => {
  const s = w.seen
  if (s === undefined) return { fresh: true, games: 0, lp: null, rating: null, roleFrom: null, moves: [] }
  const before = ladderLp(s.tier, s.rank, s.lp)
  const after = ladderLp(p.tier, p.rank, p.league_points)
  const now = p.ratings?.[rating] ?? null
  const sameRole = s.role === p.main_role
  const moves = sameRole
    ? Object.entries(p.percentiles).flatMap(([metric, v]) => {
      const was = s.percentiles[metric]
      return was === undefined || !keep(metric) || Math.abs(v - was) < MOVE_MIN
        ? []
        : [{ metric, before: was, after: v }]
    }).sort((a, b) => Math.abs(b.after - b.before) - Math.abs(a.after - a.before)).slice(0, MOVES)
    : []
  return {
    fresh: false,
    games: Math.max(0, p.games - s.games),
    lp: before === null || after === null ? null : after - before,
    rating: now === null || s.rating === null || s.ratingName !== rating
      ? null
      : Math.round((now - s.rating) * 10) / 10,
    roleFrom: sameRole ? null : s.role,
    moves
  }
}
