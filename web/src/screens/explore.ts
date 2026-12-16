// Explore: every player of the period on two metrics, as a fast point cloud cut in four quadrants at 50.
// The axes, role and minimum rank are in the address (`#/explore?x=…&y=…&role=…&tier=…`, see `routes.ts`); the
// plane columns are read as typed arrays and cached per data version, so switching back to an axis costs nothing.
import { Command, Router, Subscription, UiSchema } from "@effect/ui"
import { Html } from "@effect/ui/html"
import { Effect, Schema, Stream } from "effect"
import { type ApiMetric, Catalog, PERIODS, swr } from "../data/api.ts"
import { MIN_GAMES, shortOf, splitId } from "../data/derive.ts"
import { ApiError, errorText } from "../data/errors.ts"
import {
  invalidateRoster,
  peekColumn,
  peekNames,
  peekRoster,
  peekRows,
  PLANE_MISSING,
  PLANE_TIER_UNRANKED,
  PLANE_TIERS,
  type PlaneColumn,
  planeColumn,
  type PlaneNames,
  planeNames,
  planePuuid,
  type PlaneRoster,
  planeRoster,
  planeRows
} from "../data/plane.ts"
import { num, plural, t } from "../i18n/index.ts"
import {
  Button,
  EmptyState,
  ErrorState,
  FilterBar,
  ListRows,
  Panel,
  PercentileCell,
  PlayerCell,
  PointCloud,
  type Role,
  roleLabel,
  ROLES,
  Segmented,
  Select,
  type SelectItem,
  Skeleton,
  Split,
  Text
} from "../ui/index.ts"
import { RankBadge, type Tier } from "../ui/Lol.ts"
import { typed } from "../ui/typed.ts"
import {
  AppRoute,
  DEFAULT_EXPLORE,
  type Explore,
  exploreOf,
  type ExploreRole,
  exploreRoute,
  type ExploreSearch,
  href,
  metricRoute,
  playerRoute,
  type TierFloor
} from "./routes.ts"

const Msg = UiSchema.TaggedEnum({
  Addressed: {},
  LoadedRoster: { period: Schema.String, roster: typed<PlaneRoster>() },
  LoadedColumn: { axis: Schema.Literals(["x", "y"]), key: Schema.String, column: typed<PlaneColumn>() },
  LoadedNames: { key: Schema.String, names: typed<PlaneNames>() },
  LoadedRows: { key: Schema.String, rows: typed<ReadonlyArray<number>>() },
  Ignored: {},
  Failed: { error: ApiError },
  Retried: {},
  PickedPeriod: { value: Schema.String },
  PickedRole: { value: Schema.String },
  PickedTier: { value: Schema.String },
  ToggledWatched: {},
  ClearedFilters: {},
  PickedX: { value: Schema.String },
  PickedY: { value: Schema.String },
  OpenedPlayer: { index: Schema.Number },
  ResolvedPlayer: { index: Schema.Number, puuid: Schema.String },
  ResolveFailed: { index: Schema.Number },
  Brushed: { indices: typed<Uint32Array>() }
})
type Msg = typeof Msg.Type

const Events = UiSchema.TaggedEnum({
  PickedPeriod: { value: Schema.String }
})

const Props = Schema.Struct({
  search: typed<ExploreSearch>(),
  catalog: Schema.NullOr(Catalog),
  period: Schema.String,
  /** `idsOf(watch)`: the watchlist puuids, so the props compare as one string. */
  watched: Schema.String
})

const Model = Schema.Struct({
  explore: typed<Explore>(),
  roster: Schema.NullOr(typed<PlaneRoster>()),
  rosterPeriod: Schema.String,
  xCol: Schema.NullOr(typed<PlaneColumn>()),
  yCol: Schema.NullOr(typed<PlaneColumn>()),
  xKey: Schema.String,
  yKey: Schema.String,
  names: Schema.NullOr(typed<PlaneNames>()),
  namesKey: Schema.String,
  mask: typed<Uint8Array>(),
  maskVersion: Schema.Number,
  visible: Schema.Number,
  /** Indexes of the watched players of the roster: rings and mask bit 1. */
  watchedRows: typed<Uint32Array>(),
  watchedKey: Schema.String,
  selected: Schema.NullOr(typed<Uint32Array>()),
  watchedOnly: Schema.Boolean,
  pendingIndex: Schema.NullOr(Schema.Number),
  error: Schema.NullOr(ApiError),
  attempt: Schema.Number,
  reload: Schema.Number
})
type Model = typeof Model.Type

const trackKey = (version: string, period: string, metric: string) => `${version}|${period}|${metric}`
const namesKeyOf = (version: string, period: string) => `${version}|${period}`
const rowsKey = (version: string, period: string, ids: string) => `${version}|${period}|${ids}`
const searchKey = (search: ExploreSearch) => JSON.stringify(search)

/** The API's 1-based rows as 0-based roster indexes. */
const indexesOf = (rows: ReadonlyArray<number>) => {
  const out = new Uint32Array(rows.length)
  let at = 0
  for (const r of rows) if (Number.isInteger(r) && r > 0) out[at++] = r - 1
  return at === out.length ? out : out.slice(0, at)
}

const metricOf = (catalog: ReadonlyArray<ApiMetric>, wanted: string, fallback: string) =>
  catalog.find((m) => m.metric === wanted) ?? catalog.find((m) => m.metric === fallback) ?? catalog[0]

const metricItemsCache = new WeakMap<Catalog, ReadonlyArray<SelectItem>>()
const metricItems = (catalog: Catalog): ReadonlyArray<SelectItem> => {
  const hit = metricItemsCache.get(catalog)
  if (hit !== undefined) return hit
  const order = new Map(catalog.categories.map((c, i) => [c.id, i]))
  const labels = new Map(catalog.categories.map((c) => [c.id, c.label]))
  const items = [...catalog.metrics]
    .sort((a, b) => (order.get(a.category) ?? 99) - (order.get(b.category) ?? 99))
    .map((m) => ({ value: m.metric, label: m.label, hint: labels.get(m.category) ?? m.category }))
  metricItemsCache.set(catalog, items)
  return items
}

const TIER_KEYS = [
  "scouting.tier.IRON",
  "scouting.tier.BRONZE",
  "scouting.tier.SILVER",
  "scouting.tier.GOLD",
  "scouting.tier.PLATINUM",
  "scouting.tier.EMERALD",
  "scouting.tier.DIAMOND",
  "scouting.tier.MASTER",
  "scouting.tier.GRANDMASTER",
  "scouting.tier.CHALLENGER"
] as const
const tierLabel = (tier: string) => {
  const i = (PLANE_TIERS as ReadonlyArray<string>).indexOf(tier)
  return i < 0 ? tier : t(TIER_KEYS[i]!)
}

const tierItems = (): ReadonlyArray<SelectItem> => [
  { value: "", label: t("explore.tier.all") },
  ...PLANE_TIERS.map((tier) => ({
    value: tier,
    label: t("scouting.rank.andUp", { rank: tierLabel(tier) })
  }))
]

const ROLE_CODE: Readonly<Record<Role, number>> = { TOP: 0, JUNGLE: 1, MID: 2, BOT: 3, SUPPORT: 4 }
const roleIndex = (role: ExploreRole) => role === "ALL" ? -1 : ROLE_CODE[role]
const floorIndex = (tier: TierFloor) => tier === "" ? -1 : (PLANE_TIERS as ReadonlyArray<string>).indexOf(tier)

/** The player's rank from the roster (tier and LP; the roster has no division). */
const rankCell = (h: Html.H<Msg>, roster: PlaneRoster, i: number) => {
  const tier = roster.tier[i]!
  return tier === PLANE_TIER_UNRANKED
    ? h.span.class("faint").children("–")
    : RankBadge(h, { tier: PLANE_TIERS[tier] as Tier, lp: roster.lp[i]!, size: 14 })
}

const buildMask = (
  roster: PlaneRoster,
  explore: Explore,
  watchedRows: Uint32Array,
  watchedOnly: boolean
) => {
  const n = roster.player_id.length
  const mask = new Uint8Array(n)
  const watched = new Uint8Array(n)
  for (let k = 0; k < watchedRows.length; k++) {
    const i = watchedRows[k]!
    if (i < n) watched[i] = 1
  }
  const roleIdx = roleIndex(explore.role)
  const floor = floorIndex(explore.tier)
  let visible = 0
  for (let i = 0; i < n; i++) {
    const role = roster.role[i]!
    const tier = roster.tier[i]!
    const isWatched = watched[i] === 1
    // Below MIN_GAMES a percentile says little (one game puts a player at 0 or 100): the sheet does not show it either.
    const ok = roster.games[i]! >= MIN_GAMES && (roleIdx < 0 || role === roleIdx) &&
      (floor < 0 || (tier !== PLANE_TIER_UNRANKED && tier >= floor)) &&
      (!watchedOnly || isWatched)
    if (ok) {
      mask[i] = isWatched ? 3 : 1
      visible++
    }
  }
  return { mask, visible }
}

/** Bit 2 of the mask dims the visible points outside the selection (none without one). */
const dimOutside = (mask: Uint8Array, selected: Uint32Array | null) => {
  for (let i = 0; i < mask.length; i++) mask[i] = selected === null ? mask[i]! & 3 : (mask[i]! & 3) | 4
  if (selected !== null) { for (let k = 0; k < selected.length; k++) mask[selected[k]!] = mask[selected[k]!]! & 3 }
}

const markDataReady = (m: Model, period: string) => {
  if (
    typeof performance === "undefined" || m.roster === null || m.rosterPeriod !== period ||
    m.xCol === null || m.yCol === null ||
    m.xKey !== trackKey(m.roster.version, period, m.explore.x) ||
    m.yKey !== trackKey(m.roster.version, period, m.explore.y)
  ) return
  performance.clearMarks("explore:data-ready")
  performance.mark("explore:data-ready")
}

interface Candidate {
  readonly idx: number
  readonly score: number
}

const better = (a: Candidate, b: Candidate) => a.score > b.score || (a.score === b.score && a.idx < b.idx)
const worse = (a: Candidate, b: Candidate) => a.score < b.score || (a.score === b.score && a.idx > b.idx)

const topRows = (
  roster: PlaneRoster,
  xCol: PlaneColumn,
  yCol: PlaneColumn,
  mask: Uint8Array,
  selection: Uint32Array | null
): { readonly rows: ReadonlyArray<Candidate>; readonly total: number } => {
  const cap = 50
  const top: Array<Candidate> = []
  let worst = 0
  let total = 0
  const findWorst = () => {
    worst = 0
    for (let i = 1; i < top.length; i++) if (worse(top[i]!, top[worst]!)) worst = i
  }
  const consider = (idx: number, xv: number, yv: number) => {
    const c: Candidate = { idx, score: xv + yv }
    if (top.length < cap) {
      top.push(c)
      if (top.length === cap) findWorst()
    } else if (better(c, top[worst]!)) {
      top[worst] = c
      findWorst()
    }
  }
  const x = xCol.values
  const y = yCol.values
  if (selection !== null && selection.length > 0) {
    total = selection.length
    for (let k = 0; k < selection.length; k++) {
      const i = selection[k]!
      if ((mask[i]! & 1) === 0) continue
      const xv = x[i]!
      const yv = y[i]!
      if (xv === PLANE_MISSING || yv === PLANE_MISSING) continue
      consider(i, xv, yv)
    }
  } else {
    const n = roster.player_id.length
    for (let i = 0; i < n; i++) {
      if ((mask[i]! & 1) === 0) continue
      const xv = x[i]!
      const yv = y[i]!
      if (xv === PLANE_MISSING || yv === PLANE_MISSING || xv < 500 || yv < 500) continue
      total++
      consider(i, xv, yv)
    }
  }
  return { rows: top.sort((a, b) => (better(a, b) ? -1 : better(b, a) ? 1 : 0)), total }
}

const refresh = (
  m: Model,
  explore: Explore,
  watchedOnly: boolean,
  selected: Uint32Array | null,
  roster: PlaneRoster | null = m.roster !== null && m.rosterPeriod !== "" ? m.roster : null
): Model => {
  const built = roster === null ? null : buildMask(roster, explore, m.watchedRows, watchedOnly)
  return {
    ...m,
    explore,
    watchedOnly,
    selected,
    ...(built === null ? {} : { mask: built.mask, visible: built.visible, maskVersion: m.maskVersion + 1 })
  }
}

const Chart = (h: Html.H<Msg>, o: {
  readonly model: Model
  readonly roster: PlaneRoster
  readonly xCol: PlaneColumn
  readonly yCol: PlaneColumn
  readonly names: PlaneNames | null
  readonly explore: Explore
  readonly xMetric: ApiMetric
  readonly yMetric: ApiMetric
}) => {
  const m = o.model
  const colorByRole = o.explore.role === "ALL"
  const role = o.explore.role === "ALL" ? t("role.all") : roleLabel(o.explore.role)
  const roleQuery = o.explore.role === "ALL" ? undefined : o.explore.role
  return PointCloud(h, {
    key: "explore-cloud",
    props: {
      x: o.xCol.values,
      y: o.yCol.values,
      role: o.roster.role,
      tier: o.roster.tier,
      lp: o.roster.lp,
      mask: m.mask,
      maskVersion: m.maskVersion,
      highlighted: m.watchedRows,
      selected: m.selected,
      colorByRole,
      names: o.names,
      label: t("explore.chart", { role, x: o.xMetric.label, y: o.yMetric.label }),
      xLabel: o.xMetric.label,
      yLabel: o.yMetric.label,
      xShort: shortOf(o.xMetric),
      yShort: shortOf(o.yMetric),
      xHref: href(metricRoute(o.xMetric.metric, roleQuery)),
      yHref: href(metricRoute(o.yMetric.metric, roleQuery))
    },
    onPick: (index) => Msg.OpenedPlayer({ index }),
    onBrush: (indices) => Msg.Brushed({ indices })
  })
}

const View = (h: Html.H<Msg>, o: {
  readonly model: Model
  readonly catalog: Catalog
  readonly explore: Explore
  readonly period: string
  readonly roster: PlaneRoster
  readonly xCol: PlaneColumn | null
  readonly yCol: PlaneColumn | null
  readonly names: PlaneNames | null
}) => {
  const m = o.model
  const explore = o.explore
  const xMetric = metricOf(o.catalog.metrics, explore.x, DEFAULT_EXPLORE.x)
  const yMetric = metricOf(o.catalog.metrics, explore.y, DEFAULT_EXPLORE.y)
  if (xMetric === undefined || yMetric === undefined) {
    return h.div.class("app-page explore").children(
      EmptyState(h, { icon: "chart", title: t("explore.empty.title"), text: t("explore.empty.text") })
    )
  }
  const ready = o.xCol !== null && o.yCol !== null && m.mask.length === o.roster.player_id.length
  const chart = ready
    ? Chart(h, {
      model: m,
      roster: o.roster,
      xCol: o.xCol!,
      yCol: o.yCol!,
      names: o.names,
      explore,
      xMetric,
      yMetric
    })
    : h.div.class("explore-chart").children(Skeleton(h, { block: true, height: 540 }))
  const selecting = m.selected !== null && m.selected.length > 0
  const top = ready ? topRows(o.roster, o.xCol!, o.yCol!, m.mask, m.selected) : { rows: [], total: 0 }
  const rows = top.rows
  const items = metricItems(o.catalog)
  const visibleText = plural(top.total, { one: "chart.players.one", other: "chart.players.other" })
  const rowsView = rows.length === 0
    ? [Text(h, { tone: "faint" }).children(t("explore.empty.title"))]
    : [ListRows(h, {
      label: selecting ? t("explore.selection") : t("explore.topRight"),
      columns: [
        { key: "player", label: t("scouting.col.player"), grow: true },
        { key: "rank", label: t("scouting.col.lp") },
        { key: "x", label: shortOf(xMetric), align: "right" },
        { key: "y", label: shortOf(yMetric), align: "right" }
      ],
      rows: rows.map((r) => {
        const riotId = o.names === null ? t("explore.player", { index: num(r.idx + 1) }) : o.names.nameAt(r.idx)
        const id = splitId(riotId)
        return {
          key: String(r.idx),
          onPick: Msg.OpenedPlayer({ index: r.idx }),
          cells: [
            PlayerCell(h, { name: id.name, tag: id.tag }),
            rankCell(h, o.roster, r.idx),
            PercentileCell(h, o.xCol!.values[r.idx]! / 10),
            PercentileCell(h, o.yCol!.values[r.idx]! / 10)
          ]
        }
      })
    })]
  return h.div.class("app-page explore").attr("data-visible", String(m.visible)).children(
    h.header.class("app-head").children(
      h.div.class("app-head-main").children(h.h1.children(t("app.explore")))
    ),
    FilterBar(h, {
      key: "explore",
      period: Segmented(h, {
        label: t("scouting.period"),
        size: "sm",
        value: o.period,
        options: PERIODS.map((p) => ({ value: p, label: t("scouting.period.n", { n: p }) })),
        onPick: (value) => Msg.PickedPeriod({ value })
      }),
      role: Segmented(h, {
        label: t("explore.role"),
        size: "sm",
        value: explore.role,
        options: [
          { value: "ALL", label: t("role.all") },
          ...ROLES.map((r) => ({ value: r.role, label: r.label }))
        ],
        onPick: (value) => Msg.PickedRole({ value })
      }),
      rank: Select(h, {
        key: "explore-tier",
        label: t("explore.tier"),
        size: "sm",
        value: explore.tier,
        items: tierItems(),
        onPick: (value) => Msg.PickedTier({ value })
      }),
      filters: Button(h, {
        size: "sm",
        icon: "star",
        label: t("explore.watched"),
        pressed: m.watchedOnly
      }).on("click", Msg.ToggledWatched()),
      view: [
        Select(h, {
          key: "explore-x",
          label: t("explore.axis.x"),
          size: "sm",
          value: xMetric.metric,
          items,
          onPick: (value) => Msg.PickedX({ value })
        }),
        Select(h, {
          key: "explore-y",
          label: t("explore.axis.y"),
          size: "sm",
          value: yMetric.metric,
          items,
          onPick: (value) => Msg.PickedY({ value })
        })
      ],
      chips: [
        ...(explore.role !== "ALL"
          ? [{
            key: "role",
            name: t("scouting.chip.role"),
            value: roleLabel(explore.role),
            onRemove: Msg.PickedRole({ value: "ALL" })
          }]
          : []),
        ...(explore.tier !== ""
          ? [{
            key: "tier",
            name: t("scouting.chip.rank"),
            value: t("scouting.rank.andUp", { rank: tierLabel(explore.tier) }),
            onRemove: Msg.PickedTier({ value: "" })
          }]
          : []),
        ...(m.watchedOnly
          ? [{
            key: "watched",
            name: t("explore.chip.watched"),
            value: t("scouting.chip.yes"),
            onRemove: Msg.ToggledWatched()
          }]
          : [])
      ],
      onClear: Msg.ClearedFilters()
    }),
    Split(h, { weight: "left" }).children(
      h.div.class("explore-chart").children(chart),
      Panel(h, {
        title: selecting ? t("explore.selection") : t("explore.topRight"),
        children: [
          h.p.class("explore-count").children(visibleText),
          ...rowsView
        ]
      })
    )
  )
}

const ViewLazy = (
  h: Html.H<Msg>,
  model: Model,
  catalog: Catalog,
  roster: PlaneRoster,
  xCol: PlaneColumn | null,
  yCol: PlaneColumn | null,
  names: PlaneNames | null,
  period: string
) => View(h, { model, catalog, explore: model.explore, period, roster, xCol, yCol, names })

const ExploreBase = Html.component({
  name: "Explore",
  props: Props,
  model: Model,
  message: Msg,
  events: Events,
  restore: false
}).make({
  init: ($) => {
    const p = $.props
    const explore = exploreOf(p.search)
    const roster = peekRoster(p.period) ?? null
    const xCol = roster === null ? null : peekColumn(roster.version, p.period, explore.x) ?? null
    const yCol = roster === null ? null : peekColumn(roster.version, p.period, explore.y) ?? null
    const names = roster === null ? null : peekNames(roster.version, p.period) ?? null
    const cachedRows = roster === null ? undefined : peekRows(roster.version, p.period, p.watched)
    const watchedRows = cachedRows === undefined ? new Uint32Array(0) : indexesOf(cachedRows)
    const watchedKey = roster === null || cachedRows === undefined
      ? ""
      : rowsKey(roster.version, p.period, p.watched)
    const built = roster === null ? null : buildMask(roster, explore, watchedRows, false)
    const model: Model = {
      explore,
      roster,
      rosterPeriod: roster === null ? "" : p.period,
      xCol: xCol !== null && xCol.version === roster!.version ? xCol : null,
      yCol: yCol !== null && yCol.version === roster!.version ? yCol : null,
      xKey: xCol !== null && roster !== null && xCol.version === roster.version
        ? trackKey(roster.version, p.period, explore.x)
        : "",
      yKey: yCol !== null && roster !== null && yCol.version === roster.version
        ? trackKey(roster.version, p.period, explore.y)
        : "",
      names: names !== null && roster !== null && names.version === roster.version ? names : null,
      namesKey: names !== null && roster !== null && names.version === roster.version
        ? namesKeyOf(roster.version, p.period)
        : "",
      mask: built === null ? new Uint8Array(0) : built.mask,
      maskVersion: 0,
      visible: built === null ? 0 : built.visible,
      watchedRows,
      watchedKey,
      selected: null,
      watchedOnly: false,
      pendingIndex: null,
      error: null,
      attempt: 0,
      reload: 0
    }
    markDataReady(model, p.period)
    return model
  },
  update: ($, msg) => {
    const p = $.props
    const m = $.model
    const go = (explore: Explore) => Router.replace(AppRoute, exploreRoute(explore)).pipe(Command.asNoop)
    const setExplore = (explore: Explore) => {
      const roster = m.roster !== null && m.rosterPeriod === p.period ? m.roster : null
      return refresh(m, explore, m.watchedOnly, null, roster)
    }
    switch (msg._tag) {
      case "Addressed": {
        const asked = exploreOf(p.search)
        if (
          asked.x === m.explore.x && asked.y === m.explore.y && asked.role === m.explore.role &&
          asked.tier === m.explore.tier
        ) return m
        const roster = m.roster !== null && m.rosterPeriod === p.period ? m.roster : null
        return $.set(refresh(m, asked, m.watchedOnly, null, roster))
      }
      case "LoadedRoster": {
        if (msg.period !== p.period) return m
        if (m.roster === msg.roster && m.rosterPeriod === msg.period) return m
        const sameVersion = m.roster !== null && m.rosterPeriod === msg.period &&
          m.roster.version === msg.roster.version
        const version = msg.roster.version
        const xCol = sameVersion && m.xCol?.version === version ? m.xCol : null
        const yCol = sameVersion && m.yCol?.version === version ? m.yCol : null
        const names = sameVersion && m.names?.version === version ? m.names : null
        const key = rowsKey(version, msg.period, p.watched)
        const watchedRows = m.watchedKey === key ? m.watchedRows : new Uint32Array(0)
        const watchedKey = m.watchedKey === key ? m.watchedKey : ""
        const built = buildMask(msg.roster, m.explore, watchedRows, m.watchedOnly)
        const next: Model = {
          ...m,
          roster: msg.roster,
          rosterPeriod: msg.period,
          xCol,
          yCol,
          xKey: xCol === null ? "" : m.xKey,
          yKey: yCol === null ? "" : m.yKey,
          names,
          namesKey: names === null ? "" : m.namesKey,
          mask: built.mask,
          maskVersion: m.maskVersion + 1,
          visible: built.visible,
          watchedRows,
          watchedKey,
          selected: sameVersion ? m.selected : null,
          error: null
        }
        markDataReady(next, p.period)
        return $.set(next)
      }
      case "LoadedColumn": {
        const roster = m.roster !== null && m.rosterPeriod === p.period ? m.roster : null
        if (roster === null) return m
        const version = roster.version
        const metric = msg.axis === "x" ? m.explore.x : m.explore.y
        const key = trackKey(version, p.period, metric)
        if (msg.key !== key) return m
        if (msg.column.version !== version) {
          invalidateRoster(p.period)
          return $.set({ ...m, reload: m.reload + 1 })
        }
        if (msg.axis === "x") {
          if (m.xKey === key && m.xCol === msg.column) return m
          const next = { ...m, xCol: msg.column, xKey: key, error: null }
          markDataReady(next, p.period)
          return $.set(next)
        }
        if (m.yKey === key && m.yCol === msg.column) return m
        const next = { ...m, yCol: msg.column, yKey: key, error: null }
        markDataReady(next, p.period)
        return $.set(next)
      }
      case "LoadedNames": {
        const roster = m.roster !== null && m.rosterPeriod === p.period ? m.roster : null
        if (roster === null) return m
        const key = namesKeyOf(roster.version, p.period)
        if (msg.key !== key) return m
        if (msg.names.version !== roster.version) {
          invalidateRoster(p.period)
          return $.set({ ...m, reload: m.reload + 1 })
        }
        return m.namesKey === key && m.names === msg.names
          ? m
          : $.set({ ...m, names: msg.names, namesKey: key })
      }
      case "LoadedRows": {
        const roster = m.roster !== null && m.rosterPeriod === p.period ? m.roster : null
        if (roster === null) return m
        const key = rowsKey(roster.version, p.period, p.watched)
        if (msg.key !== key || m.watchedKey === key) return m
        const watchedRows = indexesOf(msg.rows)
        const built = buildMask(roster, m.explore, watchedRows, m.watchedOnly)
        return $.set({
          ...m,
          watchedRows,
          watchedKey: key,
          mask: built.mask,
          maskVersion: m.maskVersion + 1,
          visible: built.visible
        })
      }
      case "Ignored":
        return m
      case "Failed":
        return $.set({ ...m, error: msg.error })
      case "Retried":
        return $.set({ ...m, error: null, attempt: m.attempt + 1 })
      case "PickedPeriod":
        return $.emit(Events.PickedPeriod({ value: msg.value }))
      case "PickedRole": {
        const role: ExploreRole = msg.value === "ALL"
          ? "ALL"
          : ROLES.find((r) => r.role === msg.value)?.role ?? m.explore.role
        if (role === m.explore.role) return m
        const next = setExplore({ ...m.explore, role })
        return $.set(next).run(go(next.explore))
      }
      case "ClearedFilters": {
        const explore: Explore = { ...m.explore, role: "ALL", tier: "" }
        const roster = m.roster !== null && m.rosterPeriod === p.period ? m.roster : null
        const next = refresh(m, explore, false, null, roster)
        return $.set(next).run(go(explore))
      }
      case "PickedTier": {
        const value = msg.value === "" || (PLANE_TIERS as ReadonlyArray<string>).includes(msg.value)
          ? msg.value as TierFloor
          : m.explore.tier
        if (value === m.explore.tier) return m
        const next = setExplore({ ...m.explore, tier: value })
        return $.set(next).run(go(next.explore))
      }
      case "ToggledWatched": {
        const next = refresh(
          m,
          m.explore,
          !m.watchedOnly,
          null,
          m.roster !== null && m.rosterPeriod === p.period ? m.roster : null
        )
        return $.set(next)
      }
      case "PickedX": {
        if (msg.value === m.explore.x) return m
        const explore = { ...m.explore, x: msg.value }
        let next: Model = { ...m, explore, selected: null }
        const roster = m.roster !== null && m.rosterPeriod === p.period ? m.roster : null
        const col = roster === null ? undefined : peekColumn(roster.version, p.period, msg.value)
        if (col !== undefined && roster !== null && col.version === roster.version) {
          next = { ...next, xCol: col, xKey: trackKey(roster.version, p.period, msg.value) }
        }
        return $.set(next).run(go(explore))
      }
      case "PickedY": {
        if (msg.value === m.explore.y) return m
        const explore = { ...m.explore, y: msg.value }
        let next: Model = { ...m, explore, selected: null }
        const roster = m.roster !== null && m.rosterPeriod === p.period ? m.roster : null
        const col = roster === null ? undefined : peekColumn(roster.version, p.period, msg.value)
        if (col !== undefined && roster !== null && col.version === roster.version) {
          next = { ...next, yCol: col, yKey: trackKey(roster.version, p.period, msg.value) }
        }
        return $.set(next).run(go(explore))
      }
      case "OpenedPlayer":
        return m.pendingIndex === msg.index ? m : $.set({ ...m, pendingIndex: msg.index })
      case "ResolvedPlayer":
        if (m.pendingIndex !== msg.index) return m
        return $.set({ ...m, pendingIndex: null }).run(
          Router.push(AppRoute, playerRoute(msg.puuid)).pipe(Command.asNoop)
        )
      case "ResolveFailed":
        return m.pendingIndex === msg.index ? $.set({ ...m, pendingIndex: null }) : m
      case "Brushed": {
        const selected = msg.indices.length === 0 ? null : msg.indices
        if (m.selected === selected) return m
        dimOutside(m.mask, selected)
        return $.set({ ...m, selected, maskVersion: m.maskVersion + 1 })
      }
    }
  },
  subscriptions: ({ model, props }) => {
    const p = props
    const m = model
    const period = p.period
    const version = m.roster !== null && m.rosterPeriod === period ? m.roster.version : null
    return [
      Subscription.make("address", [searchKey(p.search)], () => Stream.make(Msg.Addressed())),
      Subscription.make(
        "plane-roster",
        [period, m.attempt, m.reload],
        () =>
          swr(
            planeRoster(period),
            (roster) => Msg.LoadedRoster({ period, roster }),
            (error) => Msg.Failed({ error })
          )
      ),
      ...(version === null ? [] : [
        Subscription.make(
          "plane-rows",
          [version, period, p.watched],
          () =>
            Stream.fromEffect(
              planeRows(p.watched, period, version).pipe(
                Effect.map((rows) => Msg.LoadedRows({ key: rowsKey(version, period, p.watched), rows })),
                Effect.catch(() => Effect.succeed(Msg.Ignored()))
              )
            )
        ),
        Subscription.make(
          "plane-names",
          [period, version, m.attempt, m.reload],
          () =>
            swr(
              planeNames(period, version),
              (names) => Msg.LoadedNames({ key: namesKeyOf(version, period), names }),
              () => Msg.Ignored()
            )
        ),
        Subscription.make(
          "plane-x",
          [period, version, m.explore.x, m.attempt, m.reload],
          () =>
            swr(
              planeColumn(period, m.explore.x, version),
              (column) => Msg.LoadedColumn({ axis: "x", key: trackKey(version, period, m.explore.x), column }),
              (error) => Msg.Failed({ error })
            )
        ),
        Subscription.make(
          "plane-y",
          [period, version, m.explore.y, m.attempt, m.reload],
          () =>
            swr(
              planeColumn(period, m.explore.y, version),
              (column) => Msg.LoadedColumn({ axis: "y", key: trackKey(version, period, m.explore.y), column }),
              (error) => Msg.Failed({ error })
            )
        )
      ]),
      ...(m.pendingIndex === null || m.roster === null ? [] : (() => {
        const index = m.pendingIndex
        const version = m.roster.version
        const id = m.roster.player_id[index]
        if (id === undefined) return []
        return [
          Subscription.make("plane-puuid", [String(index), String(id)], () =>
            Stream.fromEffect(
              planePuuid(id, m.rosterPeriod, version).pipe(
                Effect.map((puuid) => Msg.ResolvedPlayer({ index, puuid })),
                // A point that cannot be resolved is a dead click, not a broken screen: the console keeps the reason.
                Effect.catch((e) =>
                  Effect.logWarning(`plane-puuid ${id}: ${e._tag}`, e).pipe(Effect.as(Msg.ResolveFailed({ index })))
                )
              )
            ))
        ]
      })())
    ]
  },
  view: (h, m) => {
    const p = h.props
    if (m.error !== null) {
      return h.div.class("app-page explore error").children(
        ErrorState(h, { message: errorText(m.error), onRetry: Msg.Retried() })
      )
    }
    if (p.catalog === null || m.roster === null || m.rosterPeriod !== p.period) {
      return h.div.class("app-page explore").children(Skeleton(h, { lines: 6 }))
    }
    const version = m.roster.version
    const xCol = m.xKey === trackKey(version, p.period, m.explore.x) && m.xCol?.version === version
      ? m.xCol
      : peekColumn(version, p.period, m.explore.x) ?? null
    const yCol = m.yKey === trackKey(version, p.period, m.explore.y) && m.yCol?.version === version
      ? m.yCol
      : peekColumn(version, p.period, m.explore.y) ?? null
    const names = m.namesKey === namesKeyOf(version, p.period) && m.names?.version === version
      ? m.names
      : peekNames(version, p.period) ?? null
    return h.lazy(ViewLazy, m, p.catalog, m.roster, xCol, yCol, names, p.period)
  }
})

export const ExplorePage = ExploreBase
