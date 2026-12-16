import { describe, expect, it } from "@effect/vitest"
import { Effect, Layer } from "effect"
import { Api, type BinaryAnswer } from "./api.ts"
import { errorText, HttpError, NetworkError } from "./errors.ts"
import { ApiMock } from "./mock.ts"
import {
  decodeColumn,
  decodeNames,
  decodeRoster,
  invalidateRoster,
  peekColumn,
  peekNames,
  peekRows,
  PLANE_MISSING,
  planeColumn,
  planeNames,
  planeRoster,
  planeRows
} from "./plane.ts"

const writeHeader = (buffer: ArrayBuffer, magic: string, n: number, period: number) => {
  const bytes = new Uint8Array(buffer, 0, 4)
  for (let i = 0; i < 4; i++) bytes[i] = magic.charCodeAt(i)
  const dv = new DataView(buffer)
  dv.setUint32(4, n, true)
  dv.setUint32(8, period, true)
  dv.setUint32(12, 0, true)
}

const rosterBuffer = (n: number, period = 30) => {
  const buffer = new ArrayBuffer(16 + 11 * n)
  writeHeader(buffer, "PWP1", n, period)
  const ids = new Uint32Array(buffer, 16, n)
  const lp = new Uint16Array(buffer, 16 + 4 * n, n)
  const games = new Uint16Array(buffer, 16 + 6 * n, n)
  const role = new Uint8Array(buffer, 16 + 8 * n, n)
  const tier = new Uint8Array(buffer, 16 + 9 * n, n)
  const flags = new Uint8Array(buffer, 16 + 10 * n, n)
  for (let i = 0; i < n; i++) {
    ids[i] = i + 1
    lp[i] = 100 + i
    games[i] = 10 + i
    role[i] = i % 5
    tier[i] = i % 10
    flags[i] = i === 0 ? 1 : 0
  }
  return buffer
}

const columnBuffer = (values: ReadonlyArray<number>, period = 30) => {
  const buffer = new ArrayBuffer(16 + 2 * values.length)
  writeHeader(buffer, "PWM1", values.length, period)
  new Uint16Array(buffer, 16, values.length).set(values)
  return buffer
}

const namesBuffer = (names: ReadonlyArray<string>, period = 30) => {
  const encoder = new TextEncoder()
  const parts = names.map((s) => encoder.encode(s))
  const bytes = parts.reduce((sum, p) => sum + p.length, 0)
  const buffer = new ArrayBuffer(16 + 4 * (names.length + 1) + bytes)
  writeHeader(buffer, "PWN1", names.length, period)
  new DataView(buffer).setUint32(12, bytes, true)
  const offsets = new Uint32Array(buffer, 16, names.length + 1)
  const blob = new Uint8Array(buffer, 16 + 4 * (names.length + 1), bytes)
  let at = 0
  for (let i = 0; i < names.length; i++) {
    offsets[i] = at
    blob.set(parts[i]!, at)
    at += parts[i]!.length
  }
  offsets[names.length] = at
  return buffer
}

describe("the plane decoder", () => {
  it.effect("reads the roster columns without copying", () =>
    Effect.gen(function*() {
      const buffer = rosterBuffer(3)
      const roster = yield* decodeRoster(buffer, "/api/plane?period=30", "v1")
      expect(roster.version).toBe("v1")
      expect(roster.period_days).toBe(30)
      expect([...roster.player_id]).toEqual([1, 2, 3])
      expect([...roster.lp]).toEqual([100, 101, 102])
      expect([...roster.games]).toEqual([10, 11, 12])
      expect([...roster.role]).toEqual([0, 1, 2])
      expect([...roster.tier]).toEqual([0, 1, 2])
      expect([...roster.flags]).toEqual([1, 0, 0])
      expect(roster.player_id.buffer).toBe(buffer)
      expect(roster.lp.buffer).toBe(buffer)
      expect(roster.flags.buffer).toBe(buffer)
    }))

  it.effect("reads a metric column and names lazily", () =>
    Effect.gen(function*() {
      const buffer = columnBuffer([713, PLANE_MISSING, 0])
      const column = yield* decodeColumn(buffer, "/m", "v1")
      expect(column.period_days).toBe(30)
      expect([...column.values]).toEqual([713, PLANE_MISSING, 0])
      expect(column.values.buffer).toBe(buffer)
      const names = yield* decodeNames(namesBuffer(["Silent Fox#EUW", "Zany Whisker#MOCK"]), "/n", "v1")
      expect(names.count).toBe(2)
      expect(names.nameAt(0)).toBe("Silent Fox#EUW")
      expect(names.nameAt(1)).toBe("Zany Whisker#MOCK")
      expect(names.nameAt(9)).toBe("")
    }))

  it.effect("fails with DecodeError on a wrong magic or a truncated buffer", () =>
    Effect.gen(function*() {
      const wrongMagic = rosterBuffer(2)
      new Uint8Array(wrongMagic)[0] = 0x58
      const badMagic = yield* Effect.flip(decodeRoster(wrongMagic, "/bad", "v1"))
      expect(badMagic._tag).toBe("DecodeError")
      expect(errorText(badMagic)).toBe("Unexpected answer from the server")

      const truncated = rosterBuffer(4).slice(0, 20)
      const short = yield* Effect.flip(decodeRoster(truncated, "/short", "v1"))
      expect(short._tag).toBe("DecodeError")

      const column = yield* Effect.flip(decodeColumn(columnBuffer([1, 2]).slice(0, 18), "/c", "v1"))
      expect(column._tag).toBe("DecodeError")

      const names = yield* Effect.flip(decodeNames(namesBuffer(["A"]).slice(0, 20), "/n", "v1"))
      expect(names._tag).toBe("DecodeError")

      const tiny = yield* Effect.flip(decodeColumn(new ArrayBuffer(3), "/tiny", "v1"))
      expect(tiny._tag).toBe("DecodeError")
    }))
})

describe("the plane cache", () => {
  const fake = (
    answer: (url: string, etag: string | null) => Effect.Effect<BinaryAnswer, HttpError | NetworkError>
  ) => {
    const calls: Array<string> = []
    const layer = Layer.succeed(Api, {
      get: (url) => Effect.fail(new HttpError({ url, status: 500 })),
      getBuffer: (url, etag) => Effect.suspend(() => (calls.push(url), answer(url, etag))),
      championSummary: Effect.succeed([])
    })
    return { calls, layer }
  }

  it.effect("caches columns per version so switching back to a cached axis asks nothing", () => {
    const body = columnBuffer([100, 200], 30)
    const api = fake((_, etag) => Effect.succeed(etag === "e1" ? undefined : { etag: "e1", version: "v1", body }))
    return Effect.gen(function*() {
      const r = planeColumn("30", "gold_diff_15", "v1")
      const first = yield* r.fetch
      expect([...first.values]).toEqual([100, 200])
      expect(peekColumn("v1", "30", "gold_diff_15")).toBe(first)
      const again = yield* r.fetch
      expect(again).toBe(first)
      expect(api.calls).toHaveLength(1)
    }).pipe(Effect.provide(api.layer))
  })

  it.effect("reads the roster with its ETag, revalidates and forces a fetch after a version change", () => {
    let version = "v1"
    const bodies: Record<string, ArrayBuffer> = {
      v1: rosterBuffer(2),
      v2: rosterBuffer(3)
    }
    const api = fake((_, etag) =>
      Effect.succeed(
        etag === version ? undefined : { etag: version, version, body: bodies[version]! }
      )
    )
    return Effect.gen(function*() {
      const r = planeRoster("30")
      const first = yield* r.fetch
      expect(first.version).toBe("v1")
      expect(first.player_id.length).toBe(2)
      expect(api.calls).toHaveLength(1)
      expect(yield* r.fetch).toBe(first)
      expect(api.calls).toHaveLength(2)
      version = "v2"
      invalidateRoster("30")
      const next = yield* r.fetch
      expect(next.version).toBe("v2")
      expect(next.player_id.length).toBe(3)
      expect(api.calls).toHaveLength(3)
    }).pipe(Effect.provide(api.layer))
  })

  it.effect("caches the watched rows and asks the rows route with the puuids", () => {
    const calls: Array<string> = []
    const layer = Layer.succeed(Api, {
      get: (url) => {
        calls.push(url)
        return Effect.succeed({ etag: "e1", body: { rows: [2, 5] } })
      },
      getBuffer: (url) => Effect.fail(new HttpError({ url, status: 500 })),
      championSummary: Effect.succeed([])
    })
    return Effect.gen(function*() {
      const rows = yield* planeRows("a,b", "30", "v1")
      expect(rows).toEqual([2, 5])
      expect(peekRows("v1", "30", "a,b")).toBe(rows)
      expect(calls).toEqual(["/api/plane/rows?period=30&puuids=a%2Cb"])
      expect(yield* planeRows("a,b", "30", "v1")).toBe(rows)
      expect(calls).toHaveLength(1)
    }).pipe(Effect.provide(layer))
  })

  it.effect("caches names per version", () => {
    const api = fake(() => Effect.succeed({ etag: null, version: "v1", body: namesBuffer(["A#MOCK"]) }))
    return Effect.gen(function*() {
      const r = planeNames("30", "v1")
      const names = yield* r.fetch
      expect(names.nameAt(0)).toBe("A#MOCK")
      expect(yield* r.fetch).toBe(names)
      expect(peekNames("v1", "30")).toBe(names)
      expect(api.calls).toHaveLength(1)
    }).pipe(Effect.provide(api.layer))
  })
})

describe("the mock plane", () => {
  it.effect("serves 120,000 deterministic players, the snapshot first, and correlated metric columns", () =>
    Effect.gen(function*() {
      const roster = yield* planeRoster("30").fetch
      const x = yield* planeColumn("30", "gold_diff_15", roster.version).fetch
      const y = yield* planeColumn("30", "fight_damage_per_min", roster.version).fetch
      const names = yield* planeNames("30", roster.version).fetch
      expect(roster.player_id.length).toBe(120000)
      expect(roster.player_id[0]).toBe(1)
      expect(roster.player_id[119999]).toBe(120000)
      expect(roster.role[20]).toBe(0)
      expect(roster.role[21]).toBe(1)
      expect([...new Set(roster.role.slice(20))].sort()).toEqual([0, 1, 2, 3, 4])
      expect(x.values.length).toBe(120000)
      expect(y.values.length).toBe(120000)
      expect(Array.from(x.values.slice(0, 20)).some((v) => v !== 65535)).toBe(true)
      expect(Array.from(x.values).filter((v) => v === 65535).length).toBeGreaterThan(1000)
      expect(names.count).toBe(120000)
      expect(names.nameAt(0)).toContain("#MOCK")
    }).pipe(Effect.provide(ApiMock)))
})
