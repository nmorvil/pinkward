// Metric: one metric's catalog entry, its 50-bin histogram for every role (from the plane's typed column) and the
// top 10 / bottom 10 of the chosen role (`#/metric/<id>?role=…`).
import { Command, Router, Subscription, UiSchema } from "@effect/ui"
import { Html } from "@effect/ui/html"
import { Effect, Schema, Stream } from "effect"
import { type ApiMetric, Catalog, PERIODS, swr } from "../data/api.ts"
import { MIN_GAMES, splitId, unitText } from "../data/derive.ts"
import { ApiError, errorText } from "../data/errors.ts"
import {
  invalidateRoster,
  peekColumn,
  peekNames,
  peekRoster,
  PLANE_MISSING,
  type PlaneColumn,
  planeColumn,
  type PlaneNames,
  planeNames,
  planePuuid,
  type PlaneRoster,
  planeRoster
} from "../data/plane.ts"
import { num, plural, t } from "../i18n/index.ts"
import {
  Badge,
  EmptyState,
  ErrorState,
  FilterBar,
  Histogram,
  ListRows,
  Panel,
  PercentileCell,
  PlayerCell,
  type Role,
  RoleIcon,
  roleLabel,
  ROLES,
  Segmented,
  Skeleton,
  Split,
  Text
} from "../ui/index.ts"
import { typed } from "../ui/typed.ts"
import { AppRoute, DEFAULT_METRIC_ROLE, metricOf, metricRoute, type MetricSearch, playerRoute } from "./routes.ts"

const Msg = UiSchema.TaggedEnum({
  Addressed: {},
  LoadedRoster: { period: Schema.String, roster: typed<PlaneRoster>() },
  LoadedColumn: { key: Schema.String, column: typed<PlaneColumn>() },
  LoadedNames: { key: Schema.String, names: typed<PlaneNames>() },
  Ignored: {},
  Failed: { error: ApiError },
  Retried: {},
  PickedPeriod: { value: Schema.String },
  PickedRole: { value: Schema.String },
  ClearedFilters: {},
  OpenedPlayer: { index: Schema.Number },
  ResolvedPlayer: { index: Schema.Number, puuid: Schema.String },
  ResolveFailed: { index: Schema.Number }
})
type Msg = typeof Msg.Type

const Events = UiSchema.TaggedEnum({
  PickedPeriod: { value: Schema.String }
})

const Props = Schema.Struct({
  id: Schema.String,
  search: typed<MetricSearch>(),
  catalog: Schema.NullOr(Catalog),
  period: Schema.String
})

const Model = Schema.Struct({
  role: Schema.Literals(["TOP", "JUNGLE", "MID", "BOT", "SUPPORT"]),
  roster: Schema.NullOr(typed<PlaneRoster>()),
  rosterPeriod: Schema.String,
  column: Schema.NullOr(typed<PlaneColumn>()),
  columnKey: Schema.String,
  names: Schema.NullOr(typed<PlaneNames>()),
  namesKey: Schema.String,
  pendingIndex: Schema.NullOr(Schema.Number),
  error: Schema.NullOr(ApiError),
  attempt: Schema.Number,
  reload: Schema.Number
})
type Model = typeof Model.Type

const columnKey = (version: string, period: string, metric: string) => `${version}|${period}|${metric}`
const namesKey = (version: string, period: string) => `${version}|${period}`
const searchKey = (search: MetricSearch) => JSON.stringify(search)

const ROLE_CODE: Readonly<Record<Role, number>> = { TOP: 0, JUNGLE: 1, MID: 2, BOT: 3, SUPPORT: 4 }

const directionText = (direction: ApiMetric["direction"]) =>
  direction === "higher"
    ? t("metric.direction.higher")
    : direction === "lower"
    ? t("metric.direction.lower")
    : t("metric.direction.none")

const valuesCache = new WeakMap<PlaneColumn, ReadonlyArray<Float32Array>>()
/** The percentiles (0..100) of each role, from the typed column: 5 arrays, no object per player. Players with
 * fewer than MIN_GAMES games are left out, as on the sheet. */
const roleValues = (roster: PlaneRoster, column: PlaneColumn): ReadonlyArray<Float32Array> => {
  const hit = valuesCache.get(column)
  if (hit !== undefined) return hit
  const n = roster.player_id.length
  const counts = [0, 0, 0, 0, 0]
  for (let i = 0; i < n; i++) {
    const r = roster.role[i]!
    if (r < 5 && column.values[i] !== PLANE_MISSING && roster.games[i]! >= MIN_GAMES) counts[r]!++
  }
  const out = counts.map((count) => new Float32Array(count))
  const cursors = [0, 0, 0, 0, 0]
  for (let i = 0; i < n; i++) {
    const r = roster.role[i]!
    const v = column.values[i]!
    if (r >= 5 || v === PLANE_MISSING || roster.games[i]! < MIN_GAMES) continue
    out[r]![cursors[r]!++] = v / 10
  }
  valuesCache.set(column, out)
  return out
}

const rankCache = new WeakMap<PlaneColumn, Map<number, ReadonlyArray<number>>>()
/** The valid players of a role (indexes), sorted from the lowest to the highest percentile. */
const rankedIndices = (roster: PlaneRoster, column: PlaneColumn, role: number): ReadonlyArray<number> => {
  let byRole = rankCache.get(column)
  if (byRole === undefined) {
    byRole = new Map()
    rankCache.set(column, byRole)
  }
  const hit = byRole.get(role)
  if (hit !== undefined) return hit
  const out: Array<number> = []
  const n = roster.player_id.length
  for (let i = 0; i < n; i++) {
    if (roster.role[i] === role && column.values[i] !== PLANE_MISSING && roster.games[i]! >= MIN_GAMES) out.push(i)
  }
  const values = column.values
  const ids = roster.player_id
  out.sort((a, b) => (values[a]! - values[b]!) || (ids[a]! - ids[b]!))
  byRole.set(role, out)
  return out
}

const topAndBottom = (sorted: ReadonlyArray<number>) => {
  const top = sorted.slice(-10).reverse()
  const topSet = new Set(top)
  const bottom = sorted.slice(0, 10).filter((i) => !topSet.has(i))
  return { top, bottom }
}

type ApiCatalogCategory = Catalog["categories"][number]

const MetricView = (
  h: Html.H<Msg>,
  metric: ApiMetric,
  role: Role,
  period: string,
  categories: ReadonlyArray<ApiCatalogCategory>,
  roster: PlaneRoster,
  column: PlaneColumn,
  names: PlaneNames | null
) => {
  const unit = unitText(metric.unit).trim() || "–"
  const category = categories.find((c) => c.id === metric.category)?.label ?? metric.category
  const perRole = roleValues(roster, column)
  const roleCode = ROLE_CODE[role]
  const ranked = rankedIndices(roster, column, roleCode)
  const { top, bottom } = topAndBottom(ranked)
  const list = (label: string, indices: ReadonlyArray<number>) =>
    Panel(h, {
      title: label,
      children: indices.length === 0
        ? [Text(h, { tone: "faint" }).children(t("metric.none"))]
        : [ListRows(h, {
          label,
          columns: [
            { key: "player", label: t("scouting.col.player"), grow: true },
            { key: "pct", label: t("player.col.percentile"), align: "right", wide: true },
            { key: "games", label: t("scouting.col.games"), align: "right", hideOnPhone: true }
          ],
          rows: indices.map((i) => {
            const riotId = names === null ? t("explore.player", { index: num(i + 1) }) : names.nameAt(i)
            const id = splitId(riotId)
            return {
              key: String(i),
              onPick: Msg.OpenedPlayer({ index: i }),
              cells: [
                PlayerCell(h, { name: id.name, tag: id.tag }),
                PercentileCell(h, column.values[i]! / 10, metric.direction === "none"),
                num(roster.games[i] ?? 0)
              ]
            }
          })
        })]
    })
  return h.div.class("app-page metric").children(
    h.header.class("app-head").children(
      h.div.class("app-head-main").children(
        h.h1.children(metric.label),
        metric.description !== "" && h.p.class("metric-desc").children(metric.description),
        h.div.class("app-head-meta").children(
          Badge(h, category),
          Text(h, { tone: "muted", size: "sm" }).children(t("metric.unit", { unit })),
          Text(h, { tone: "muted", size: "sm" }).children(
            t("metric.direction", { direction: directionText(metric.direction) })
          )
        )
      )
    ),
    FilterBar(h, {
      key: "metric",
      period: Segmented(h, {
        label: t("scouting.period"),
        size: "sm",
        value: period,
        options: PERIODS.map((p) => ({ value: p, label: t("scouting.period.n", { n: p }) })),
        onPick: (value) => Msg.PickedPeriod({ value })
      }),
      role: Segmented(h, {
        label: t("metric.role"),
        size: "sm",
        value: role,
        options: ROLES.map((r) => ({ value: r.role, label: r.label })),
        onPick: (value) => Msg.PickedRole({ value })
      }),
      chips: role === DEFAULT_METRIC_ROLE
        ? []
        : [{
          key: "role",
          name: t("scouting.chip.role"),
          value: roleLabel(role),
          onRemove: Msg.ClearedFilters()
        }],
      onClear: Msg.ClearedFilters()
    }),
    Split(h, { weight: "left" }).children(
      Panel(h, {
        title: t("metric.distribution"),
        children: [
          h.div.class("metric-roles").children(
            ROLES.map(({ role: r }, i) => {
              const values = perRole[i]!
              return h.div.key(r).class("metric-role").children(
                h.div.class("metric-role-head").children(
                  RoleIcon(h, r, { showLabel: true }),
                  Text(h, { tone: "faint", size: "sm" }).children(
                    values.length === 0
                      ? t("metric.none")
                      : plural(values.length, { one: "chart.players.one", other: "chart.players.other" })
                  )
                ),
                values.length > 0 && Histogram(h, {
                  key: `metric-${metric.metric}-${r}`,
                  values,
                  title: `${roleLabel(r)} · ${metric.label}`,
                  bins: 50,
                  domain: [0, 100]
                })
              )
            })
          )
        ]
      }),
      h.div.class("ui-stack gap-md").children(
        list(t("metric.top", { role: roleLabel(role) }), top),
        list(t("metric.bottom", { role: roleLabel(role) }), bottom)
      )
    )
  )
}

const MetricBase = Html.component({
  name: "Metric",
  props: Props,
  model: Model,
  message: Msg,
  events: Events,
  restore: false
}).make({
  init: ($) => {
    const p = $.props
    const role = metricOf(p.search)
    const roster = peekRoster(p.period) ?? null
    const column = roster === null ? null : peekColumn(roster.version, p.period, p.id) ?? null
    const names = roster === null ? null : peekNames(roster.version, p.period) ?? null
    return {
      role,
      roster,
      rosterPeriod: roster === null ? "" : p.period,
      column: column !== null && roster !== null && column.version === roster.version ? column : null,
      columnKey: column !== null && roster !== null && column.version === roster.version
        ? columnKey(roster.version, p.period, p.id)
        : "",
      names: names !== null && roster !== null && names.version === roster.version ? names : null,
      namesKey: names !== null && roster !== null && names.version === roster.version
        ? namesKey(roster.version, p.period)
        : "",
      pendingIndex: null,
      error: null,
      attempt: 0,
      reload: 0
    }
  },
  update: ($, msg) => {
    const p = $.props
    const m = $.model
    switch (msg._tag) {
      case "Addressed": {
        const asked = metricOf(p.search)
        return asked === m.role ? m : $.set({ ...m, role: asked })
      }
      case "LoadedRoster": {
        if (msg.period !== p.period) return m
        if (m.roster === msg.roster && m.rosterPeriod === msg.period) return m
        const sameVersion = m.roster !== null && m.rosterPeriod === msg.period &&
          m.roster.version === msg.roster.version
        const version = msg.roster.version
        const column = sameVersion && m.column?.version === version ? m.column : null
        const names = sameVersion && m.names?.version === version ? m.names : null
        return $.set({
          ...m,
          roster: msg.roster,
          rosterPeriod: msg.period,
          column,
          columnKey: column === null ? "" : m.columnKey,
          names,
          namesKey: names === null ? "" : m.namesKey,
          error: null
        })
      }
      case "LoadedColumn": {
        const roster = m.roster !== null && m.rosterPeriod === p.period ? m.roster : null
        if (roster === null) return m
        const key = columnKey(roster.version, p.period, p.id)
        if (msg.key !== key) return m
        if (msg.column.version !== roster.version) {
          invalidateRoster(p.period)
          return $.set({ ...m, reload: m.reload + 1 })
        }
        return m.columnKey === key && m.column === msg.column
          ? m
          : $.set({ ...m, column: msg.column, columnKey: key, error: null })
      }
      case "LoadedNames": {
        const roster = m.roster !== null && m.rosterPeriod === p.period ? m.roster : null
        if (roster === null) return m
        const key = namesKey(roster.version, p.period)
        if (msg.key !== key) return m
        if (msg.names.version !== roster.version) {
          invalidateRoster(p.period)
          return $.set({ ...m, reload: m.reload + 1 })
        }
        return m.namesKey === key && m.names === msg.names ? m : $.set({ ...m, names: msg.names, namesKey: key })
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
        const role = ROLES.find((r) => r.role === msg.value)?.role ?? m.role
        if (role === m.role) return m
        return $.set({ ...m, role }).run(
          Router.replace(AppRoute, metricRoute(p.id, role)).pipe(Command.asNoop)
        )
      }
      case "ClearedFilters": {
        if (m.role === DEFAULT_METRIC_ROLE) return m
        return $.set({ ...m, role: DEFAULT_METRIC_ROLE }).run(
          Router.replace(AppRoute, metricRoute(p.id, DEFAULT_METRIC_ROLE)).pipe(Command.asNoop)
        )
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
          "plane-column",
          [period, version, p.id, m.attempt, m.reload],
          () =>
            swr(
              planeColumn(period, p.id, version),
              (column) => Msg.LoadedColumn({ key: columnKey(version, period, p.id), column }),
              (error) => Msg.Failed({ error })
            )
        ),
        Subscription.make(
          "plane-names",
          [period, version, m.attempt, m.reload],
          () =>
            swr(
              planeNames(period, version),
              (names) => Msg.LoadedNames({ key: namesKey(version, period), names }),
              () => Msg.Ignored()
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
      return h.div.class("app-page metric error").children(
        ErrorState(h, { message: errorText(m.error), onRetry: Msg.Retried() })
      )
    }
    if (p.catalog === null || m.roster === null || m.rosterPeriod !== p.period) {
      return h.div.class("app-page metric").children(Skeleton(h, { lines: 6 }))
    }
    const version = m.roster.version
    const expectedKey = columnKey(version, p.period, p.id)
    const column = m.columnKey === expectedKey && m.column?.version === version
      ? m.column
      : peekColumn(version, p.period, p.id) ?? null
    if (column === null || column.version !== version) {
      return h.div.class("app-page metric").children(Skeleton(h, { lines: 6 }))
    }
    const metric = p.catalog.metrics.find((x) => x.metric === p.id)
    if (metric === undefined) {
      return h.div.class("app-page metric").children(
        EmptyState(h, {
          icon: "chart",
          title: t("metric.unknown.title"),
          text: t("metric.unknown.text", { id: p.id })
        })
      )
    }
    const names = m.namesKey === namesKey(version, p.period) && m.names?.version === version
      ? m.names
      : peekNames(version, p.period) ?? null
    return MetricView(h, metric, m.role, p.period, p.catalog.categories, m.roster, column, names)
  }
})

export const MetricPage = MetricBase
