// Scouting: "which players should I look at?" A filterable, sortable table of percentiles.
// The server filters, sorts and paginates (`/api/players`): the table holds the pages loaded so far. Its filters are
// its own state, written in the address (`routes.ts`) and read back from it when a link or the browser's back asks
// for another table.
import { Command, Component, Router, Subscription, UiSchema } from "@effect/ui"
import { Html } from "@effect/ui/html"
import { Schema, Stream } from "effect"
import {
  type ApiCategory,
  type ApiMetric,
  ApiPlayer,
  ApiRatingInfo,
  Catalog,
  type ChampionNames,
  type PlayersQuery
} from "../data/api.ts"
import { championDisplayName, PERIODS, players, swr, viaApi } from "../data/api.ts"
import { API_ROLE, type ScoutRow, scoutRow, shortOf } from "../data/derive.ts"
import { ApiError, errorText } from "../data/errors.ts"
import { idsOf, type Watchlist } from "../data/watch.ts"
import { num, t } from "../i18n/index.ts"
import {
  Button,
  type Column,
  DataTable,
  ErrorState,
  FilterBar,
  PercentileCell,
  PlayerCell,
  RankLabel,
  rankLabel,
  RoleIcon,
  ROLES,
  Row,
  SearchInput,
  Segmented,
  Select,
  type SelectItem,
  Stack,
  Stepper,
  Text,
  type Tier,
  TierToggle,
  WatchStar
} from "../ui/index.ts"
import { typed } from "../ui/typed.ts"

import {
  AppRoute,
  defaultSort,
  FRESH_TABLE,
  namesTable,
  ratingOf,
  sameSearch,
  type Search,
  searchOf,
  type Table,
  tableAddress,
  tableOf
} from "./routes.ts"

const Msg = UiSchema.TaggedEnum({
  /** The address changed (a link, the browser's back): it may name another table. */
  Addressed: {},
  LoadedList: { key: Schema.String, players: Schema.Array(ApiPlayer), total: Schema.Number, offset: Schema.Number },
  FailedList: { error: ApiError },
  Retried: {},
  Typed: { value: Schema.String },
  PickedCategory: { value: Schema.String },
  PickedPeriod: { value: Schema.String },
  PickedRating: { value: Schema.String },
  AddedFilter: { value: Schema.String },
  RemovedFilter: { key: Schema.String },
  ClearedFilters: {},
  SortedBy: { key: Schema.String, desc: Schema.Boolean },
  LoadMore: {},
  OpenedRow: { id: Schema.String },
  HoveredRow: { id: Schema.String },
  OpenedChampions: {},
  ToggledWatch: { puuid: Schema.String, riotId: Schema.String },
  Ignored: {}
})
type Msg = typeof Msg.Type

/** The most metric columns of a category. The table shows the first 5 on a laptop, 6 from 1500 px, all from 1800 px. */
const MAX_COLUMNS = 8
const FROM = (i: number) => (i < 5 ? undefined : i < 6 ? 1500 : 1800)

/** The rating column: the score on the champion when one is filtered, else on all champions. Sorting is the server's. */
const ratingColumn = (info: ApiRatingInfo, onChampion: boolean): Column<ScoutRow> => ({
  key: `rating:${info.rating}`,
  label: t("scouting.col.rating"),
  title: info.label,
  width: 88,
  align: "right",
  descFirst: true,
  sortable: true,
  render: (h, r) => PercentileCell(h, onChampion ? (r.championRating ?? null) : (r.ratings[info.rating] ?? null))
})

/** The star of a row: marks or unmarks the player (the row does not open). */
export const watchStar = <M>(
  h: Html.H<M>,
  r: { readonly id: string; readonly name: string; readonly tag: string; readonly watched: boolean },
  act: (action: string) => M
) =>
  WatchStar(h, {
    on: r.watched,
    quiet: true,
    label: r.watched ? t("watch.star.remove", { name: r.name }) : t("watch.star.add", { name: r.name })
  }).on("click", act("watch"))

const baseColumns = (rating: ApiRatingInfo | undefined, champion: string): ReadonlyArray<Column<ScoutRow>> => [
  {
    key: "player",
    label: t("scouting.col.player"),
    width: 240,
    render: (h, r, act) =>
      h.span.class("sc-player").children(
        PlayerCell(h, {
          name: r.name,
          tag: r.tag,
          tier: r.tier,
          // On a phone the role and the rank sit under the name (their columns are hidden there).
          sub: h.span.class("ui-phone-only").children(
            r.role === undefined ? false : RoleIcon(h, r.role),
            RankLabel(h, { tier: r.tier, ...(r.division === undefined ? {} : { division: r.division }), lp: r.lp })
          )
        }),
        watchStar(h, r, act)
      )
  },
  {
    key: "role",
    label: t("scouting.col.role"),
    width: 96,
    hideOnPhone: true,
    render: (h, r) => r.role === undefined ? "–" : RoleIcon(h, r.role, { showLabel: true })
  },
  ...(rating === undefined ? [] : [ratingColumn(rating, champion !== "")]),
  ...(champion === "" ? [] : [{
    key: "champion_games",
    label: t("scouting.col.championGames"),
    width: 88,
    align: "right" as const,
    render: (_h: Html.H<Msg>, r: ScoutRow) => r.championGames === undefined ? "–" : num(r.championGames)
  }]),
  {
    key: "lp",
    label: t("scouting.col.lp"),
    width: 136,
    align: "right",
    descFirst: true,
    sortable: true,
    hideOnPhone: true,
    render: (h, r) =>
      RankLabel(h, { tier: r.tier, ...(r.division === undefined ? {} : { division: r.division }), lp: r.lp })
  },
  {
    key: "games",
    label: t("scouting.col.games"),
    width: 72,
    align: "right",
    descFirst: true,
    sortable: true,
    hideOnPhone: true,
    render: (_h, r) => num(r.games)
  },
  {
    key: "winrate",
    label: t("scouting.col.winrate"),
    width: 80,
    align: "right",
    descFirst: true,
    sortable: true,
    hideOnPhone: true,
    render: (_h, r) => `${num(r.winrate * 100, 1)}%`
  }
]

const columnCache = new WeakMap<ReadonlyArray<ApiMetric>, Map<string, ReadonlyArray<Column<ScoutRow>>>>()

/** The metrics of a category, from the catalog (`category`): the flagship ones first. Overview: one flagship per category. */
const metricsOf = (catalog: ReadonlyArray<ApiMetric>, categories: ReadonlyArray<ApiCategory>, category: string) =>
  category === "overview"
    ? categories.flatMap((c) => catalog.find((m) => m.category === c.id && m.featured) ?? [])
    : catalog.filter((m) => m.category === category)
      .sort((a, b) => Number(b.featured) - Number(a.featured)).slice(0, MAX_COLUMNS)

const columnsFor = (
  catalog: ReadonlyArray<ApiMetric>,
  categories: ReadonlyArray<ApiCategory>,
  category: string,
  rating: ApiRatingInfo | undefined,
  champion: string
) => {
  let byCategory = columnCache.get(catalog)
  if (byCategory === undefined) columnCache.set(catalog, byCategory = new Map())
  const cacheKey = `${category}|${rating?.rating ?? ""}|${champion}`
  const hit = byCategory.get(cacheKey)
  if (hit !== undefined) return hit
  const columns = [
    ...baseColumns(rating, champion),
    ...metricsOf(catalog, categories, category).map((m, i): Column<ScoutRow> => {
      const from = FROM(i)
      return {
        key: m.metric,
        label: shortOf(m),
        title: m.label,
        width: 104,
        align: "right",
        descFirst: true,
        sortable: true,
        slim: true,
        ...(from === undefined ? {} : { from }),
        // A metric with no good side (`direction: none`) is shown without color.
        render: (h, r) => PercentileCell(h, r.percentiles[m.metric] ?? null, m.direction === "none")
      }
    })
  ]
  byCategory.set(cacheKey, columns)
  return columns
}

// ---- Filters (the server applies them) -----------------------------------------------------------

const nameOf = (f: string) => f.split("=")[0]!

/** Sets a filter: a filter of the same name is changed in place, else the new one goes last. */
export const addFilter = (filters: ReadonlyArray<string>, value: string) =>
  filters.some((f) => nameOf(f) === nameOf(value))
    ? filters.map((f) => nameOf(f) === nameOf(value) ? value : f)
    : [...filters, value]

// The rank filter (`tier=`) holds tiers and divisions of Diamond, as the API takes them ("MASTER,DIAMOND_I"); the
// league points filter (`lp=`) holds "min-max", either side empty.
const APEX = ["CHALLENGER", "GRANDMASTER", "MASTER"] as const
const DIVISIONS = ["I", "II", "III", "IV"] as const
const DIAMONDS = DIVISIONS.map((d) => `DIAMOND_${d}`)
/** Every rung of the filter, from the top. */
const LADDER: ReadonlyArray<string> = [...APEX, ...DIAMONDS]
const TIER_NAME = {
  CHALLENGER: () => t("scouting.tier.CHALLENGER"),
  GRANDMASTER: () => t("scouting.tier.GRANDMASTER"),
  MASTER: () => t("scouting.tier.MASTER"),
  DIAMOND: () => t("scouting.tier.DIAMOND")
} as const

const rungsOf = (value: string): ReadonlySet<string> =>
  new Set(value.split(",").filter((x) => x !== "").flatMap((x) => x === "DIAMOND" ? DIAMONDS : [x]))

const tierValue = (rungs: ReadonlySet<string>) => {
  const diamonds = DIVISIONS.filter((d) => rungs.has(`DIAMOND_${d}`))
  return `tier=${
    [
      ...APEX.filter((x) => rungs.has(x)),
      ...(diamonds.length === DIVISIONS.length ? ["DIAMOND"] : diamonds.map((d) => `DIAMOND_${d}`))
    ].join(",")
  }`
}

const divisionName = (d: (typeof DIVISIONS)[number]) =>
  rankLabel("DIAMOND", (DIVISIONS.indexOf(d) + 1) as 1 | 2 | 3 | 4)

/** "Master and above", "D2 and above", "Challenger", else the list ("Master, D1"). */
const rankText = (value: string) => {
  const rungs = rungsOf(value)
  const at = LADDER.flatMap((r, i) => rungs.has(r) ? [i] : [])
  if (at.length === 0) return t("scouting.rank.any")
  if (at.every((v, i) => v === i)) {
    const lowest = LADDER[at.length - 1]!
    const name = lowest === "DIAMOND_IV"
      ? TIER_NAME.DIAMOND()
      : lowest.startsWith("DIAMOND_")
      ? divisionName(lowest.slice(8) as (typeof DIVISIONS)[number])
      : TIER_NAME[lowest as (typeof APEX)[number]]()
    return at.length === 1 ? name : t("scouting.rank.andUp", { rank: name })
  }
  const diamonds = DIVISIONS.filter((d) => rungs.has(`DIAMOND_${d}`))
  return [
    ...APEX.filter((x) => rungs.has(x)).map((x) => TIER_NAME[x]()),
    ...(diamonds.length === DIVISIONS.length ? [TIER_NAME.DIAMOND()] : diamonds.map(divisionName))
  ].join(", ")
}

const toggled = (rungs: ReadonlySet<string>, add: boolean, items: ReadonlyArray<string>) => {
  const next = new Set(rungs)
  for (const x of items) {
    if (add) next.add(x)
    else next.delete(x)
  }
  return next
}

/** The rank filter's panel: the tiers, then the divisions of Diamond. */
const rankEditor = (h: Html.H<Msg>, value: string) => {
  const rungs = rungsOf(value)
  const set = (next: ReadonlySet<string>) => Msg.AddedFilter({ value: tierValue(next) })
  const allDiamond = DIAMONDS.every((d) => rungs.has(d))
  return [
    Stack(h, { gap: "sm" }).children(
      Text(h, { tone: "faint", size: "sm" }).children(t("scouting.rank.tiers")),
      Row(h, { gap: "sm" }).children(
        APEX.map((x) =>
          TierToggle(h, { tier: x, label: TIER_NAME[x](), pressed: rungs.has(x) }).on(
            "click",
            set(toggled(rungs, !rungs.has(x), [x]))
          )
        ),
        TierToggle(h, { tier: "DIAMOND" satisfies Tier, label: TIER_NAME.DIAMOND(), pressed: allDiamond }).on(
          "click",
          set(toggled(rungs, !allDiamond, DIAMONDS))
        )
      )
    ),
    Stack(h, { gap: "sm" }).children(
      Text(h, { tone: "faint", size: "sm" }).children(t("scouting.rank.divisions")),
      Row(h, { gap: "sm" }).children(
        DIVISIONS.map((d) => {
          const on = rungs.has(`DIAMOND_${d}`)
          return Button(h, { size: "sm", label: divisionName(d), pressed: on }).on(
            "click",
            set(toggled(rungs, !on, [`DIAMOND_${d}`]))
          )
        })
      )
    )
  ]
}

const lpBounds = (value: string) => {
  const [min = "", max = ""] = value.split("-")
  return { min, max }
}

const lpText = (value: string) => {
  const { max, min } = lpBounds(value)
  const n = (x: string) => num(Number(x))
  return min === "" && max === ""
    ? t("scouting.lp.any")
    : max === ""
    ? t("scouting.lp.atLeast", { lp: n(min) })
    : min === ""
    ? t("scouting.lp.atMost", { lp: n(max) })
    : t("scouting.lp.range", { min: n(min), max: n(max) })
}

const LP_STEP = 100
const LP_PRESETS = [500, 1000, 1500]

/** The league points filter's panel: a minimum and a maximum, typed or moved by 100, and a few floors. */
const lpEditor = (h: Html.H<Msg>, value: string) => {
  const { max, min } = lpBounds(value)
  const set = (lo: string, hi: string) => Msg.AddedFilter({ value: `lp=${lo}-${hi}` })
  const bound = (label: string, v: string, start: number, onChange: (v: string) => Msg) =>
    Stepper(h, {
      label,
      showLabel: true,
      value: v,
      step: LP_STEP,
      start,
      min: 0,
      placeholder: t("scouting.lp.none"),
      onChange
    })
  return [
    Stack(h, { gap: "sm" }).children(
      bound(t("scouting.lp.min"), min, 500, (v) => set(v, max)),
      bound(t("scouting.lp.max"), max, 1000, (v) => set(min, v))
    ),
    Row(h, { gap: "sm" }).children(
      LP_PRESETS.map((lp) =>
        Button(h, {
          size: "sm",
          variant: "ghost",
          label: t("scouting.lp.atLeast", { lp: num(lp) }),
          pressed: min === String(lp) && max === ""
        }).on("click", set(String(lp), ""))
      )
    )
  ]
}

const rankItems = (): ReadonlyArray<SelectItem> => [
  { value: tierValue(new Set(APEX)), label: t("scouting.filter.rankMaster") },
  { value: tierValue(new Set(["CHALLENGER", "GRANDMASTER"])), label: t("scouting.filter.rankGm") },
  { value: tierValue(new Set(DIAMONDS)), label: t("scouting.filter.rankDiamond") },
  ...LP_PRESETS.slice(0, 2).map((lp) => ({ value: `lp=${lp}-`, label: t("scouting.filter.lp", { lp: num(lp) }) }))
]

const chipOf = (h: Html.H<Msg>, f: string, championNames: ChampionNames) => {
  const [k, v = ""] = f.split("=")
  return k === "role"
    ? { name: t("scouting.chip.role"), value: ROLES.find((r) => r.role === v)?.label ?? v }
    : k === "champion"
    ? { name: t("scouting.chip.champion"), value: championDisplayName(v, championNames) }
    : k === "tier"
    ? { name: t("scouting.chip.rank"), value: rankText(v), edit: rankEditor(h, v) }
    : k === "lp"
    ? { name: t("scouting.chip.lp"), value: lpText(v), edit: lpEditor(h, v) }
    : k === "watch"
    ? { name: t("scouting.chip.watch"), value: t("scouting.chip.yes") }
    : { name: t("scouting.chip.tracked"), value: t("scouting.chip.yes") }
}

// ---- The screen ----------------------------------------------------------------------------------

const ScoutingView = (h: Html.H<Msg>, o: {
  readonly rows: ReadonlyArray<ScoutRow>
  readonly total: number
  readonly catalog: ReadonlyArray<ApiMetric>
  readonly categories: ReadonlyArray<ApiCategory>
  readonly ratings: ReadonlyArray<ApiRatingInfo>
  /** The rating the table shows (and sorts on by default). */
  readonly rating: string
  readonly championNames: ChampionNames
  readonly category: string
  readonly filters: ReadonlyArray<string>
  readonly query: string
  readonly period: string
  readonly sort: { readonly key: string; readonly desc: boolean }
  readonly loading: boolean
  readonly loadingMore: boolean
  /** How many players the watchlist has (the empty table of the "Watched" filter says why it is empty). */
  readonly watched: number
}) => {
  const watchOnly = o.filters.includes("watch=1")
  const roleValue = filterValue(o.filters, "role")
  const present = new Set(o.catalog.map((m) => m.category))
  const more = o.rows.length < o.total
  const info = o.ratings.find((r) => r.rating === o.rating)
  const champion = o.filters.find((f) => f.startsWith("champion="))?.slice("champion=".length) ?? ""
  const championName = championDisplayName(champion, o.championNames)
  return [
    h.header.class("app-head").children(
      h.div.class("app-head-main").children(h.h1.children(t("app.scouting"))),
      h.div.class("app-head-actions").children(
        h.div.class("scout-search").children(
          SearchInput(h, {
            label: t("scouting.search"),
            placeholder: t("scouting.search"),
            value: o.query,
            onInput: (value) => Msg.Typed({ value }),
            onClear: Msg.Typed({ value: "" })
          })
        )
      )
    ),
    FilterBar(h, {
      key: "scouting",
      period: Segmented(h, {
        label: t("scouting.period"),
        size: "sm",
        value: o.period,
        options: PERIODS.map((p) => ({ value: p, label: t("scouting.period.n", { n: p }) })),
        onPick: (value) => Msg.PickedPeriod({ value })
      }),
      role: Segmented(h, {
        label: t("player.role"),
        size: "sm",
        value: roleValue === "" ? "ALL" : roleValue,
        options: [
          { value: "ALL", label: t("role.all") },
          ...ROLES.map((r) => ({ value: r.role, label: r.label }))
        ],
        onPick: (value) => Msg.AddedFilter({ value: value === "ALL" ? "role=" : `role=${value}` })
      }),
      rank: Select(h, {
        key: "scouting-rank",
        label: t("scouting.filter.rankLp"),
        trigger: t("scouting.filter.rankLp"),
        icon: "filter",
        size: "sm",
        items: rankItems(),
        onPick: (value) => Msg.AddedFilter({ value })
      }),
      champion: Button(h, { size: "sm", icon: "search", label: t("scouting.champion"), pressed: champion !== "" }).on(
        "click",
        Msg.OpenedChampions()
      ),
      filters: [
        Button(h, { size: "sm", icon: "star", label: t("scouting.chip.watch"), pressed: watchOnly }).on(
          "click",
          Msg.AddedFilter({ value: watchOnly ? "watch=" : "watch=1" })
        )
      ],
      view: [
        Segmented(h, {
          label: t("scouting.category"),
          size: "sm",
          value: o.category,
          options: [
            { value: "overview", label: t("cat.overview") },
            ...o.categories.filter((c) => present.has(c.id)).map((c) => ({ value: c.id, label: c.label }))
          ],
          onPick: (value) => Msg.PickedCategory({ value })
        }),
        o.ratings.length > 1 && Select(h, {
          key: "rating",
          label: t("scouting.rating"),
          size: "sm",
          value: o.rating,
          items: o.ratings.map((r) => ({ value: r.rating, label: r.label })),
          onPick: (value) => Msg.PickedRating({ value })
        })
      ],
      // Keyed by the filter's name: a chip edited in its panel stays the same chip (the panel stays open).
      chips: o.filters.map((f) => ({
        key: nameOf(f),
        ...chipOf(h, f, o.championNames),
        onRemove: Msg.RemovedFilter({ key: f })
      })),
      onClear: Msg.ClearedFilters()
    }),
    DataTable(h, {
      key: `scouting-${o.category}-${o.rating}-${champion}`,
      label: championName === "" ? t("scouting.table") : `${t("scouting.table")}, ${championName}`,
      columns: columnsFor(o.catalog, o.categories, o.category, info, champion),
      rows: o.rows,
      loading: o.loading,
      remote: true,
      openOnClick: true,
      more,
      initialSort: o.sort,
      onSort: (key, desc) => Msg.SortedBy({ key, desc }),
      onEnd: Msg.LoadMore(),
      onOpen: (id) => Msg.OpenedRow({ id }),
      onHover: (id) => Msg.HoveredRow({ id }),
      onAction: (id, action) => {
        const r = action === "watch" ? o.rows.find((x) => x.id === id) : undefined
        return r === undefined ? Msg.Ignored() : Msg.ToggledWatch({ puuid: r.id, riotId: `${r.name}#${r.tag}` })
      },
      emptyTitle: watchOnly && o.watched === 0 ? t("watch.empty.title") : t("scouting.empty.title"),
      emptyText: watchOnly && o.watched === 0 ? t("watch.empty.text") : t("scouting.empty.text")
    }),
    h.div.class("app-foot").children(
      Text(h, { tone: "faint" }).children(t("scouting.shown", { n: num(o.rows.length), total: num(o.total) })),
      more && Button(h, { size: "sm", label: t("scouting.more"), disabled: o.loadingMore }).on("click", Msg.LoadMore())
    )
  ]
}

// ---- The component -------------------------------------------------------------------------------

/** The rows the table asks for at a time. */
export const PAGE_SIZE = 50

/** The value of a filter, "" when off. */
const filterValue = (filters: ReadonlyArray<string>, name: string) =>
  filters.find((x) => x.startsWith(`${name}=`))?.slice(name.length + 1) ?? ""

/** The role filter as the API takes it. */
const roleFilter = (filters: ReadonlyArray<string>) => {
  const role = filterValue(filters, "role")
  return role === "" ? "" : (API_ROLE[role as keyof typeof API_ROLE] ?? "")
}

type ListQuery = Omit<PlayersQuery, "limit" | "offset">

/** What the table asks the server, whatever the page. */
export const listQuery = (table: Table, rating: string, period: string, watch: Watchlist): ListQuery => {
  const [lpMin = "", lpMax = ""] = filterValue(table.filters, "lp").split("-")
  return {
    ...(table.filters.includes("watch=1") ? { ids: idsOf(watch) } : {}),
    period,
    role: roleFilter(table.filters),
    q: table.query.trim(),
    tracked: table.filters.includes("tracked=1"),
    champion: filterValue(table.filters, "champion"),
    tier: filterValue(table.filters, "tier"),
    lp_min: lpMin,
    lp_max: lpMax,
    sort: table.sort === "" ? defaultSort(rating) : table.sort,
    dir: table.dir
  }
}

/** What a list answers for: the rows shown are stale while they have another key. */
export const listKey = (q: ListQuery) =>
  [q.period, q.role, q.q, q.tracked ? "1" : "", q.champion, q.tier, q.lp_min, q.lp_max, q.sort, q.dir, q.ids ?? "-"]
    .join("|")

const page = (q: ListQuery, offset: number) =>
  players({ ...q, ...(q.ids === undefined ? {} : { ids: q.ids }), limit: PAGE_SIZE, offset })

const loaded =
  (key: string, offset: number) => (p: { readonly players: ReadonlyArray<ApiPlayer>; readonly total: number }) =>
    Msg.LoadedList({ key, players: p.players, total: p.total, offset })

/** A page after the first ones (the first is the subscription's). */
class LoadPage extends Command.Service<LoadPage>()("pinkward/scouting/LoadPage", {
  args: { key: Schema.String, query: typed<ListQuery>(), offset: Schema.Number },
  success: Msg,
  stream: true,
  mode: "switch"
}) {
  static readonly layer = this.toLayer(
    viaApi.stream(({ key, offset, query }: { key: string; query: ListQuery; offset: number }) =>
      swr(page(query, offset), loaded(key, offset), (error) => Msg.FailedList({ error }))
    )
  )
}

const Events = UiSchema.TaggedEnum({
  Opened: { id: Schema.String },
  Hovered: { id: Schema.String },
  OpenedChampions: {},
  ToggledWatch: { puuid: Schema.String, riotId: Schema.String }
})

const Props = Schema.Struct({
  /** The search of the last scouting address (`routes.ts`). */
  search: typed<Search>(),
  period: Schema.String,
  /** On screen: it loads and writes the address only then (else it is parked, see `App.ts`). */
  active: Schema.Boolean,
  catalog: Schema.NullOr(Catalog),
  /** Null until the API answers: the default sort waits for it. */
  ratings: Schema.NullOr(Schema.Array(ApiRatingInfo)),
  championNames: typed<ChampionNames>(),
  watch: typed<Watchlist>()
})
type Props = typeof Props.Type

const Model = Schema.Struct({
  table: typed<Table>(),
  /** The pages loaded so far, the players matching in all, and the query they answer (`listKey`). */
  list: Schema.NullOr(Schema.Array(ApiPlayer)),
  total: Schema.Number,
  listKey: Schema.String,
  loadingMore: Schema.Boolean,
  error: Schema.NullOr(ApiError),
  /** Counts the retries: a retry starts the first page's load again. */
  attempt: Schema.Number
})
type Model = typeof Model.Type

const queryOf = (table: Table, p: Props) => listQuery(table, ratingOf(table, p.ratings ?? []), p.period, p.watch)

/** The rows on screen: the model's when they answer the filters on, else the first page in the cache, else the
 * model's, stale (dimmed until the answer). */
const shownList = (m: Model, p: Props) => {
  const q = queryOf(m.table, p)
  const key = listKey(q)
  if (m.listKey === key) return { q, key, list: m.list, total: m.total, stale: false }
  const hit = page(q, 0).peek()
  return hit === undefined
    ? { q, key, list: m.list, total: m.total, stale: m.list !== null }
    : { q, key, list: hit.players, total: hit.total, stale: false }
}

const rowsCache = new WeakMap<object, { readonly watch: Watchlist; readonly rows: ReadonlyArray<ScoutRow> }>()
/** The rows of a page, with their stars: built again only when the page or the watchlist changes. */
const rowsOf = (list: ReadonlyArray<ApiPlayer>, watch: Watchlist) => {
  const hit = rowsCache.get(list)
  if (hit !== undefined && hit.watch === watch) return hit.rows
  const ids = new Set(watch.map((w) => w.puuid))
  const rows = list.map((p) => scoutRow(p, ids.has(p.puuid)))
  rowsCache.set(list, { watch, rows })
  return rows
}

const ScoutingBase = Html.component({
  name: "Scouting",
  props: Props,
  model: Model,
  message: Msg,
  events: Events,
  // The pages loaded are the cache's, not worth writing in the browser's history.
  restore: false
}).make({
  init: ($) => {
    const p = $.props
    return {
      table: namesTable(p.search) ? tableOf(p.search) : FRESH_TABLE,
      list: null,
      total: 0,
      listKey: "",
      loadingMore: false,
      error: null,
      attempt: 0
    }
  },
  update: ($, msg) => {
    const p = $.props
    const m = $.model
    /** A new table: its address written, its rows asked by the subscription. */
    const show = (table: Table) => {
      const next = { ...m, table, loadingMore: false }
      return p.active
        ? $.set(next).run(
          Router.replace(AppRoute, tableAddress(table, p.period, p.ratings ?? [])).pipe(
            Command.asNoop
          )
        )
        : $.set(next)
    }
    switch (msg._tag) {
      case "Addressed": {
        // A bare `#/` keeps the table on screen; an address naming another table sets it.
        if (!namesTable(p.search) || sameSearch(p.search, searchOf(m.table, p.period, p.ratings ?? []))) return m
        // The filters kept keep their place (the chips do not move); the new ones go last.
        const asked = tableOf(p.search)
        const filters = [
          ...m.table.filters.flatMap((f) => asked.filters.find((x) => nameOf(x) === nameOf(f)) ?? []),
          ...asked.filters.filter((x) => !m.table.filters.some((f) => nameOf(f) === nameOf(x)))
        ]
        return $.set({ ...m, table: { ...asked, filters }, loadingMore: false })
      }
      case "LoadedList": {
        const key = listKey(queryOf(m.table, p))
        if (msg.key !== key || (msg.offset === 0 && msg.players === m.list && key === m.listKey)) return m
        const before = (m.listKey === key ? m.list : null) ?? []
        // A page comes twice when the kept one is shown first: it replaces its own rows, never adds them again.
        return $.set({
          ...m,
          list: msg.offset === 0 ? msg.players : [...before.slice(0, msg.offset), ...msg.players],
          listKey: key,
          total: msg.total,
          loadingMore: false,
          error: null
        })
      }
      case "FailedList":
        return $.set({ ...m, error: msg.error, loadingMore: false })
      case "Retried":
        return $.set({ ...m, error: null, attempt: m.attempt + 1 })
      case "Typed":
        return show({ ...m.table, query: msg.value })
      case "PickedCategory":
        // The sort goes back to the default: the sorted metric may not be a column of the new category.
        return show({ ...m.table, category: msg.value, sort: "", dir: "desc" })
      case "PickedRating":
        return show({ ...m.table, rating: msg.value, sort: `rating:${msg.value}`, dir: "desc" })
      case "PickedPeriod":
        // The period is the application's (the sheets use it too): the address carries it to `App`.
        return p.active
          ? $.run(
            Router.replace(AppRoute, tableAddress(m.table, msg.value, p.ratings ?? []))
              .pipe(Command.asNoop)
          )
          : m
      case "AddedFilter": {
        const name = msg.value.slice(0, msg.value.indexOf("="))
        const empty = msg.value.endsWith("=") || msg.value === "lp=-"
        return show({
          ...m.table,
          filters: empty
            ? m.table.filters.filter((x) => !x.startsWith(`${name}=`))
            : addFilter(m.table.filters, msg.value)
        })
      }
      case "RemovedFilter":
        return show({ ...m.table, filters: m.table.filters.filter((x) => x !== msg.key) })
      case "ClearedFilters":
        return show({ ...m.table, filters: [] })
      case "SortedBy":
        return show({ ...m.table, sort: msg.key, dir: msg.desc ? "desc" : "asc" })
      case "LoadMore": {
        const s = shownList(m, p)
        const have = s.list?.length ?? 0
        // Not while the rows shown answer older filters: the next page would follow rows of another list.
        if (m.loadingMore || s.list === null || s.stale || have >= s.total) return m
        return $.set({ ...m, loadingMore: true }).run(LoadPage.make({ key: s.key, query: s.q, offset: have }))
      }
      case "OpenedRow":
        return $.emit(Events.Opened({ id: msg.id }))
      case "HoveredRow":
        return $.emit(Events.Hovered({ id: msg.id }))
      case "OpenedChampions":
        return $.emit(Events.OpenedChampions())
      case "ToggledWatch":
        return $.emit(Events.ToggledWatch({ puuid: msg.puuid, riotId: msg.riotId }))
      case "Ignored":
        return m
    }
  },
  subscriptions: ({ model, props }) => {
    const p = props
    const m = model
    const q = queryOf(m.table, p)
    const key = listKey(q)
    // The first page follows the filters on screen. Its default sort needs the ratings, unless the address named one.
    const ready = p.active && (p.ratings !== null || m.table.sort !== "")
    return [
      Subscription.make("address", searchKey(p.search), () => Stream.make(Msg.Addressed())),
      ...(ready
        ? [
          Subscription.make(
            "list",
            [key, m.attempt],
            () => swr(page(q, 0), loaded(key, 0), (error) => Msg.FailedList({ error }))
          )
        ]
        : [])
    ]
  },
  view: (h, model) => {
    const p = h.props
    const m = model
    if (m.error !== null) {
      return h.div.class("app-page error").children(
        ErrorState(h, { message: errorText(m.error), onRetry: Msg.Retried() })
      )
    }
    const s = shownList(m, p)
    return h.lazy(
      view,
      s.stale,
      s.list,
      s.total,
      p.catalog,
      p.ratings,
      ratingOf(m.table, p.ratings ?? []),
      p.championNames,
      m.table,
      p.period,
      m.loadingMore,
      p.watch
    )
  }
})

const searchKey = (search: Search) => JSON.stringify(search)

// The table as `h.lazy` builds it: from its inputs only, so that a parked table whose inputs did not change is neither
// built nor patched.
const view = (
  h: Html.H<Msg>,
  stale: boolean,
  list: ReadonlyArray<ApiPlayer> | null,
  total: number,
  catalog: Catalog | null,
  ratings: ReadonlyArray<ApiRatingInfo> | null,
  rating: string,
  championNames: ChampionNames,
  table: Table,
  period: string,
  loadingMore: boolean,
  watch: Watchlist
) =>
  h.div.class(`app-page scouting fill${stale ? " stale" : ""}`).children(ScoutingView(h, {
    rows: list === null ? [] : rowsOf(list, watch),
    total,
    catalog: catalog?.metrics ?? [],
    categories: catalog?.categories ?? [],
    ratings: ratings ?? [],
    rating,
    championNames,
    category: table.category,
    filters: table.filters,
    query: table.query,
    period,
    sort: { key: table.sort === "" ? defaultSort(rating) : table.sort, desc: table.dir === "desc" },
    loading: list === null || catalog === null,
    loadingMore,
    watched: watch.length
  }))

export const ScoutingPage = ScoutingBase.pipe(Component.provide(LoadPage.layer))
