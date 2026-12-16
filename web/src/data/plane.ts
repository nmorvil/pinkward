// The player plane: binary columns read as typed arrays without parsing, cached per data version so switching axes
// costs nothing. The API contract is in `docs/ARCHITECTURE.md` / the plane routes (`src/serve/plane.rs`).
import { Effect, Schema } from "effect"
import { Api, type Resource } from "./api.ts"
import { type ApiError, DecodeError } from "./errors.ts"

/** Role codes of the roster (`get("role")`): TOP, JUNGLE, MIDDLE, BOTTOM, UTILITY, unknown. */
export const PLANE_ROLES = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY"] as const
export const PLANE_ROLE_UNKNOWN = 255
/** Tier codes of the roster: IRON to CHALLENGER, then unranked. */
export const PLANE_TIERS = [
  "IRON",
  "BRONZE",
  "SILVER",
  "GOLD",
  "PLATINUM",
  "EMERALD",
  "DIAMOND",
  "MASTER",
  "GRANDMASTER",
  "CHALLENGER"
] as const
export const PLANE_TIER_UNRANKED = 255
/** No percentile for the metric (the player has no games in the role). */
export const PLANE_MISSING = 65535

export interface PlaneRoster {
  readonly version: string
  readonly period_days: number
  readonly player_id: Uint32Array
  readonly lp: Uint16Array
  readonly games: Uint16Array
  readonly role: Uint8Array
  readonly tier: Uint8Array
  readonly flags: Uint8Array
}

export interface PlaneColumn {
  readonly version: string
  readonly period_days: number
  readonly values: Uint16Array
}

export interface PlaneNames {
  readonly version: string
  readonly period_days: number
  readonly count: number
  readonly offsets: Uint32Array
  readonly blob: Uint8Array
  /** The Riot ID at `index` (the same row order as the roster). */
  readonly nameAt: (index: number) => string
}

const MAGIC_ROSTER = "PWP1"
const MAGIC_COLUMN = "PWM1"
const MAGIC_NAMES = "PWN1"
const HEADER = 16
const enc = encodeURIComponent

const parse = <A>(url: string, f: () => A): Effect.Effect<A, DecodeError> =>
  Effect.suspend(() => {
    try {
      return Effect.succeed(f())
    } catch (e) {
      return Effect.fail(new DecodeError({ url, issue: e instanceof Error ? e.message : String(e) }))
    }
  })

const checkHeader = (buffer: ArrayBuffer, magic: string) => {
  if (buffer.byteLength < HEADER) throw new Error(`header truncated: ${buffer.byteLength} bytes`)
  const bytes = new Uint8Array(buffer, 0, 4)
  for (let i = 0; i < 4; i++) {
    if (bytes[i] !== magic.charCodeAt(i)) throw new Error(`bad magic: expected ${magic}`)
  }
}

const view = (buffer: ArrayBuffer) => new DataView(buffer)
const expectedLength = (bytes: number, actual: number) => {
  if (actual !== bytes) throw new Error(`bad length: expected ${bytes} bytes, got ${actual}`)
}

/** Decode the roster header and columns; zero-copy on the aligned columns. */
export const decodeRoster = (
  buffer: ArrayBuffer,
  url: string,
  version: string
): Effect.Effect<PlaneRoster, DecodeError> =>
  parse(url, () => {
    checkHeader(buffer, MAGIC_ROSTER)
    const dv = view(buffer)
    const n = dv.getUint32(4, true)
    const period = dv.getUint32(8, true)
    expectedLength(HEADER + 11 * n, buffer.byteLength)
    return {
      version,
      period_days: period,
      player_id: new Uint32Array(buffer, HEADER, n),
      lp: new Uint16Array(buffer, HEADER + 4 * n, n),
      games: new Uint16Array(buffer, HEADER + 6 * n, n),
      role: new Uint8Array(buffer, HEADER + 8 * n, n),
      tier: new Uint8Array(buffer, HEADER + 9 * n, n),
      flags: new Uint8Array(buffer, HEADER + 10 * n, n)
    }
  })

/** Decode a metric column (percentiles in tenths of a point, 0..1000, 65535 for none). */
export const decodeColumn = (
  buffer: ArrayBuffer,
  url: string,
  version: string
): Effect.Effect<PlaneColumn, DecodeError> =>
  parse(url, () => {
    checkHeader(buffer, MAGIC_COLUMN)
    const dv = view(buffer)
    const n = dv.getUint32(4, true)
    const period = dv.getUint32(8, true)
    expectedLength(HEADER + 2 * n, buffer.byteLength)
    return { version, period_days: period, values: new Uint16Array(buffer, HEADER, n) }
  })

/** Decode the names blob: offsets into the UTF-8 blob, decoded lazily on hover. */
export const decodeNames = (
  buffer: ArrayBuffer,
  url: string,
  version: string
): Effect.Effect<PlaneNames, DecodeError> =>
  parse(url, () => {
    checkHeader(buffer, MAGIC_NAMES)
    const dv = view(buffer)
    const n = dv.getUint32(4, true)
    const period = dv.getUint32(8, true)
    const bytes = dv.getUint32(12, true)
    const offsetsAt = HEADER
    const blobAt = offsetsAt + 4 * (n + 1)
    expectedLength(blobAt + bytes, buffer.byteLength)
    const offsets = new Uint32Array(buffer, offsetsAt, n + 1)
    const blob = new Uint8Array(buffer, blobAt, bytes)
    let previous = 0
    for (let i = 0; i <= n; i++) {
      const at = offsets[i]!
      if (at < previous || at > bytes) throw new Error(`bad name offset at ${i}`)
      previous = at
    }
    if (offsets[0] !== 0 || offsets[n] !== bytes) throw new Error("name offsets do not cover the blob")
    const decoder = new TextDecoder()
    return {
      version,
      period_days: period,
      count: n,
      offsets,
      blob,
      nameAt: (index: number) => {
        if (!Number.isInteger(index) || index < 0 || index >= n) return ""
        return decoder.decode(blob.subarray(offsets[index]!, offsets[index + 1]!))
      }
    }
  })

// ---- Client cache per data version ----------------------------------------------------------------

interface RosterEntry {
  readonly etag: string | null
  readonly roster: PlaneRoster
}

const rosterCache = new Map<string, RosterEntry>()
const rosterResources = new Map<string, Resource<PlaneRoster>>()
const columnCache = new Map<string, PlaneColumn>()
const columnResources = new Map<string, Resource<PlaneColumn>>()
const namesCache = new Map<string, PlaneNames>()
const namesResources = new Map<string, Resource<PlaneNames>>()
const puuidCache = new Map<string, string>()
const rowsCache = new Map<string, ReadonlyArray<number>>()

const columnKey = (version: string, period: string, metric: string) => `${version}|${period}|${metric}`
const namesKey = (version: string, period: string) => `${version}|${period}`
const rowsKey = (version: string, period: string, ids: string) => `${version}|${period}|${ids}`

/** A newer data version makes the old columns and names unusable (the row order may have moved). */
const pruneOldVersions = (version: string) => {
  for (const key of columnCache.keys()) if (!key.startsWith(`${version}|`)) columnCache.delete(key)
  for (const key of namesCache.keys()) if (!key.startsWith(`${version}|`)) namesCache.delete(key)
  for (const key of puuidCache.keys()) if (!key.startsWith(`${version}|`)) puuidCache.delete(key)
  for (const key of rowsCache.keys()) if (!key.startsWith(`${version}|`)) rowsCache.delete(key)
}

/** The roster of a period. Revalidates with the ETag; a new `x-pinkward-data` version refetches everything. */
export const planeRoster = (period: string): Resource<PlaneRoster> => {
  const hit = rosterResources.get(period)
  if (hit !== undefined) return hit
  const path = `/api/plane?period=${enc(period)}`
  const resource: Resource<PlaneRoster> = {
    key: path,
    peek: () => rosterCache.get(period)?.roster,
    fetch: Effect.gen(function*() {
      const prev = rosterCache.get(period)
      const answer = yield* (yield* Api).getBuffer(path, prev?.etag ?? null)
      if (answer === undefined) return prev!.roster
      if (prev !== undefined && prev.roster.version === answer.version) {
        rosterCache.set(period, { etag: answer.etag, roster: prev.roster })
        return prev.roster
      }
      const roster = yield* decodeRoster(answer.body, path, answer.version)
      rosterCache.set(period, { etag: answer.etag, roster })
      pruneOldVersions(roster.version)
      return roster
    }),
    warm: Effect.void
  }
  rosterResources.set(period, resource)
  return resource
}

/** Forces the next roster fetch to ask the server (used when a column names another data version). */
export const invalidateRoster = (period: string) => {
  const prev = rosterCache.get(period)
  if (prev !== undefined) rosterCache.set(period, { etag: null, roster: prev.roster })
  else rosterCache.delete(period)
}

export const peekRoster = (period: string) => rosterCache.get(period)?.roster

/**
 * One metric's percentile column for a roster version. A column already cached for that version answers at once,
 * without a request: switching back to a cached axis costs nothing.
 */
export const planeColumn = (period: string, metric: string, version: string): Resource<PlaneColumn> => {
  const resourceKey = `${version}|${period}|${metric}`
  const hit = columnResources.get(resourceKey)
  if (hit !== undefined) return hit
  const path = `/api/plane/metric?period=${enc(period)}&metric=${enc(metric)}`
  const key = columnKey(version, period, metric)
  const resource: Resource<PlaneColumn> = {
    key: `${path}#${version}`,
    peek: () => columnCache.get(key),
    fetch: Effect.gen(function*() {
      const cached = columnCache.get(key)
      if (cached !== undefined) return cached
      const answer = yield* (yield* Api).getBuffer(path, null)
      if (answer === undefined) {
        return yield* Effect.fail(new DecodeError({ url: path, issue: "unexpected 304" }))
      }
      const column = yield* decodeColumn(answer.body, path, answer.version)
      columnCache.set(columnKey(column.version, period, metric), column)
      return column
    }),
    warm: Effect.void
  }
  columnResources.set(resourceKey, resource)
  return resource
}

export const peekColumn = (version: string, period: string, metric: string) =>
  columnCache.get(columnKey(version, period, metric))

/** The Riot IDs of a roster version, loaded after the first paint. */
export const planeNames = (period: string, version: string): Resource<PlaneNames> => {
  const resourceKey = namesKey(version, period)
  const hit = namesResources.get(resourceKey)
  if (hit !== undefined) return hit
  const path = `/api/plane/names?period=${enc(period)}`
  const key = namesKey(version, period)
  const resource: Resource<PlaneNames> = {
    key: `${path}#${version}`,
    peek: () => namesCache.get(key),
    fetch: Effect.gen(function*() {
      const cached = namesCache.get(key)
      if (cached !== undefined) return cached
      const answer = yield* (yield* Api).getBuffer(path, null)
      if (answer === undefined) {
        return yield* Effect.fail(new DecodeError({ url: path, issue: "unexpected 304" }))
      }
      const names = yield* decodeNames(answer.body, path, answer.version)
      namesCache.set(namesKey(names.version, period), names)
      return names
    }),
    warm: Effect.void
  }
  namesResources.set(resourceKey, resource)
  return resource
}

export const peekNames = (version: string, period: string) => namesCache.get(namesKey(version, period))

const PuuidAnswer = Schema.Struct({ puuid: Schema.String })

/** The puuid of a roster row (`player_id` column, 1-based), to open the player sheet on click. */
export const planePuuid = (
  row: number,
  period: string,
  version: string
): Effect.Effect<string, ApiError, Api> =>
  Effect.gen(function*() {
    const key = `${version}|${period}|${row}`
    const hit = puuidCache.get(key)
    if (hit !== undefined) return hit
    const path = `/api/plane/puuid/${row}?period=${encodeURIComponent(period)}`
    const answer = yield* (yield* Api).get(path, null)
    if (answer === undefined) {
      return yield* Effect.fail(new DecodeError({ url: path, issue: "unexpected 304" }))
    }
    const decoded = yield* Schema.decodeUnknownEffect(PuuidAnswer)(answer.body).pipe(
      Effect.mapError((e) => new DecodeError({ url: path, issue: e.message }))
    )
    puuidCache.set(key, decoded.puuid)
    return decoded.puuid
  })

const RowsAnswer = Schema.Struct({ rows: Schema.Array(Schema.Number) })

/** The 1-based roster rows of the watched puuids (stable comma-separated ids), unknown puuids left out. */
export const planeRows = (
  ids: string,
  period: string,
  version: string
): Effect.Effect<ReadonlyArray<number>, ApiError, Api> =>
  Effect.gen(function*() {
    const key = rowsKey(version, period, ids)
    const hit = rowsCache.get(key)
    if (hit !== undefined) return hit
    const path = `/api/plane/rows?period=${encodeURIComponent(period)}&puuids=${encodeURIComponent(ids)}`
    const answer = yield* (yield* Api).get(path, null)
    if (answer === undefined) {
      return yield* Effect.fail(new DecodeError({ url: path, issue: "unexpected 304" }))
    }
    const decoded = yield* Schema.decodeUnknownEffect(RowsAnswer)(answer.body).pipe(
      Effect.mapError((e) => new DecodeError({ url: path, issue: e.message }))
    )
    rowsCache.set(key, decoded.rows)
    return decoded.rows
  })

export const peekRows = (version: string, period: string, ids: string) => rowsCache.get(rowsKey(version, period, ids))
