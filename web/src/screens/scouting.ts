// Scouting: "which players should I look at?" A filterable, sortable table of percentiles.
// The server filters, sorts and paginates (`/api/players`): the table holds the pages loaded so far.
import type { Html } from "@effect/ui/html"
import type { ApiCategory, ApiMetric, ApiRatingInfo, ChampionNames } from "../data/api.ts"
import { championDisplayName, PERIODS } from "../data/api.ts"
import { type ScoutRow, shortOf } from "../data/derive.ts"
import { num, t } from "../i18n/index.ts"
import {
  Button,
  type Column,
  DataTable,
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
import { type AppMsg, M } from "./msg.ts"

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
    render: (_h: Html.H<AppMsg>, r: ScoutRow) => r.championGames === undefined ? "–" : num(r.championGames)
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
const addFilter = (filters: ReadonlyArray<string>, value: string) =>
  filters.some((f) => nameOf(f) === nameOf(value))
    ? filters.map((f) => nameOf(f) === nameOf(value) ? value : f)
    : [...filters, value]
export { addFilter }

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
const rankEditor = (h: Html.H<AppMsg>, value: string) => {
  const rungs = rungsOf(value)
  const set = (next: ReadonlySet<string>) => M.AddedFilter({ value: tierValue(next) })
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
const lpEditor = (h: Html.H<AppMsg>, value: string) => {
  const { max, min } = lpBounds(value)
  const set = (lo: string, hi: string) => M.AddedFilter({ value: `lp=${lo}-${hi}` })
  const bound = (label: string, v: string, start: number, onChange: (v: string) => AppMsg) =>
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

const filterItems = (): ReadonlyArray<SelectItem> => [
  { value: "watch=1", label: t("scouting.filter.watch") },
  ...ROLES.map((r) => ({ value: `role=${r.role}`, label: t("scouting.filter.role", { role: r.label }) })),
  { value: "tracked=1", label: t("scouting.filter.tracked") },
  { value: tierValue(new Set(APEX)), label: t("scouting.filter.rankMaster") },
  { value: tierValue(new Set(["CHALLENGER", "GRANDMASTER"])), label: t("scouting.filter.rankGm") },
  { value: tierValue(new Set(DIAMONDS)), label: t("scouting.filter.rankDiamond") },
  ...LP_PRESETS.slice(0, 2).map((lp) => ({ value: `lp=${lp}-`, label: t("scouting.filter.lp", { lp: num(lp) }) }))
]

const chipOf = (h: Html.H<AppMsg>, f: string, championNames: ChampionNames) => {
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

export const Scouting = (h: Html.H<AppMsg>, o: {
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
  const present = new Set(o.catalog.map((m) => m.category))
  const more = o.rows.length < o.total
  const info = o.ratings.find((r) => r.rating === o.rating)
  const champion = o.filters.find((f) => f.startsWith("champion="))?.slice("champion=".length) ?? ""
  const championName = championDisplayName(champion, o.championNames)
  return [
    h.div.class("app-tools").children(
      SearchInput(h, {
        label: t("scouting.search"),
        placeholder: t("scouting.search"),
        value: o.query,
        onInput: (value) => M.Typed({ value }),
        onClear: M.Typed({ value: "" })
      }),
      h.div.class("app-tools-side").children(
        Button(h, { size: "sm", icon: "search", label: t("scouting.champion"), pressed: champion !== "" }).on(
          "click",
          M.OpenedPalette({ mode: "champion" })
        ),
        o.ratings.length > 1 && Select(h, {
          key: "rating",
          label: t("scouting.rating"),
          size: "sm",
          value: o.rating,
          items: o.ratings.map((r) => ({ value: r.rating, label: r.label })),
          onPick: (value) => M.PickedRating({ value })
        }),
        Segmented(h, {
          label: t("scouting.period"),
          size: "sm",
          value: o.period,
          options: PERIODS.map((p) => ({ value: p, label: t("scouting.period.n", { n: p }) })),
          onPick: (value) => M.PickedPeriod({ value })
        })
      )
    ),
    Segmented(h, {
      label: t("scouting.category"),
      value: o.category,
      options: [
        { value: "overview", label: t("cat.overview") },
        ...o.categories.filter((c) => present.has(c.id)).map((c) => ({ value: c.id, label: c.label }))
      ],
      onPick: (value) => M.PickedCategory({ value })
    }),
    FilterBar(h, {
      // Keyed by the filter's name: a chip edited in its panel stays the same chip (the panel stays open).
      chips: o.filters.map((f) => ({
        key: nameOf(f),
        ...chipOf(h, f, o.championNames),
        onRemove: M.RemovedFilter({ key: f })
      })),
      available: filterItems(),
      onAdd: (value) => M.AddedFilter({ value }),
      onClear: M.ClearedFilters()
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
      onSort: (key, desc) => M.SortedBy({ key, desc }),
      onEnd: M.LoadMore(),
      onOpen: (id) => M.OpenedRow({ id }),
      onHover: (id) => M.HoveredRow({ id }),
      onAction: (id, action) => {
        const r = action === "watch" ? o.rows.find((x) => x.id === id) : undefined
        return r === undefined ? M.Ignored() : M.ToggledWatch({ puuid: r.id, riotId: `${r.name}#${r.tag}` })
      },
      emptyTitle: watchOnly && o.watched === 0 ? t("watch.empty.title") : t("scouting.empty.title"),
      emptyText: watchOnly && o.watched === 0 ? t("watch.empty.text") : t("scouting.empty.text")
    }),
    h.div.class("app-foot").children(
      Text(h, { tone: "faint" }).children(t("scouting.shown", { n: num(o.rows.length), total: num(o.total) })),
      more && Button(h, { size: "sm", label: t("scouting.more"), disabled: o.loadingMore }).on("click", M.LoadMore())
    )
  ]
}
