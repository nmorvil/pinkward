// Player sheet: "how good is this player, and at what?" One page read from top to bottom, no tabs:
// the key figures, one filter bar (role, champion, period) that drives everything, the profile and its short
// reading, the champions, every metric, then the form (last games, duos, LP). Each row has blocks of the same height.
import { Subscription, UiSchema, type View } from "@effect/ui"
import { Html } from "@effect/ui/html"
import { Schema } from "effect"
import {
  type ApiCategory,
  type ApiMetric,
  ApiPlayer,
  ApiPlayerDetail,
  ApiRatingInfo,
  Catalog,
  type ChampionNames,
  PlayerContext
} from "../data/api.ts"
import { championDisplayName, PERIODS, player, playerContext, swr } from "../data/api.ts"
import {
  API_ROLE,
  defaultRating,
  entriesOf,
  MIN_GAMES,
  overviewSeries,
  parseUtc,
  pctOf,
  ranked,
  rolesOf,
  shortOf,
  splitId,
  spreadText,
  toDivision,
  toRole,
  toTier,
  valueText
} from "../data/derive.ts"
import { ApiError, errorText } from "../data/errors.ts"
import { date, num, t } from "../i18n/index.ts"
import {
  Button,
  ChampionIcon,
  championIconUrl,
  ContextFooter,
  Dialog,
  EmptyState,
  ErrorState,
  ExportPngButton,
  FilterBar,
  isTopTier,
  KDA,
  ListRows,
  LpCurve,
  type LpPoint,
  MetricGrid,
  noHover,
  Panel,
  PercentileBar,
  PercentileCell,
  PizzaChart,
  pizzaSvg,
  PlayerHeader,
  RankCrest,
  rankLabel,
  type Role,
  RoleIcon,
  ROLES,
  Segmented,
  Select,
  ShareCard,
  type ShareCardPlayer,
  Skeleton,
  Split,
  Stat,
  StatTile,
  StatTiles,
  Text,
  WinLoss
} from "../ui/index.ts"
import { typed } from "../ui/typed.ts"
import { RatingTiles } from "./rating.ts"
import { href, metricRoute, playerRoute } from "./routes.ts"

const Msg = UiSchema.TaggedEnum({
  LoadedDetail: { key: Schema.String, detail: ApiPlayerDetail },
  LoadedContext: { key: Schema.String, context: PlayerContext },
  Failed: { error: ApiError },
  Retried: {},
  PickedRole: { value: Schema.String },
  PickedChampion: { value: Schema.String },
  PickedPeriod: { value: Schema.String },
  ClearedRole: {},
  ClearedFilters: {},
  ToggledPool: {},
  ToggledGames: {},
  ToggledWatch: { puuid: Schema.String, riotId: Schema.String },
  OpenedCompare: {},
  OpenedExport: {},
  ClosedExport: {}
})
type Msg = typeof Msg.Type

/** Strengths and weaknesses of "In brief". */
const BRIEF = 5
/** Champions listed before "Show all". */
const POOL_ROWS = 8
/** The columns of the champion table that are percentiles: the flagship metrics, one per category. */
const POOL_METRICS = 5
/** Last games shown, then with "Show more". */
const GAMES = 10

export const roleLabel = (r: Role) => ROLES.find((x) => x.role === r)?.label ?? r

/** The role the sheet is about: the one picked if the player has it, else the main role. */
export const roleOf = (d: ApiPlayerDetail, wanted: string): Role => {
  const roles = rolesOf(d.roles, d.main_role)
  return roles.find((r) => r === wanted) ?? toRole(d.main_role) ?? roles[0] ?? "MID"
}

/** What the page and the share card need to know about a player. */
export const profileOf = (d: ApiPlayerDetail, role: Role) => {
  const { name, tag } = splitId(d.riot_id)
  const card: ShareCardPlayer = {
    name,
    tag,
    role,
    tier: toTier(d.tier),
    ...(toDivision(d) === undefined ? {} : { division: toDivision(d)! }),
    lp: d.league_points ?? 0,
    meta: t("player.card.meta", { role: roleLabel(role) })
  }
  return { d, role, name, tag, card }
}

/** The states of the ranked solo entry still seen in the period, oldest first. */
const lpPoints = (c: PlayerContext): ReadonlyArray<LpPoint> => {
  const solo = c.rankHistory.filter((r) => r.queue_type === "RANKED_SOLO_5x5" && Number.isFinite(r.ladder))
  if (solo.length === 0) return []
  const points = solo.map((r): LpPoint => ({
    at: parseUtc(r.collected_at).getTime(),
    seenUntil: parseUtc(r.seen_until).getTime(),
    ladder: r.ladder,
    tier: r.tier,
    rank: r.rank,
    lp: r.league_points,
    wins: r.wins,
    losses: r.losses
  })).sort((a, b) => a.at - b.at)
  return points.length === 1 && points[0]!.seenUntil <= points[0]!.at ? [] : points
}

const rankAt = (p: LpPoint) => `${rankLabel(toTier(p.tier), toDivision({ tier: p.tier, rank: p.rank }))} ${num(p.lp)}`

const champion = (h: Html.H<Msg>, id: number, riotName: string, names: ChampionNames) => {
  const name = championDisplayName(riotName, names, id)
  return h.span.class("ui-player").children(
    ChampionIcon(h, { id, name, size: 20 }),
    h.span.class("ui-player-name").children(name)
  )
}

// ---- The key figures -----------------------------------------------------------------------------

/** Under the LP of an apex tier, its name: the tile has room for it, unlike the table's short form. */
const TOP_TIER_NAMES: Partial<Record<ShareCardPlayer["tier"], () => string>> = {
  CHALLENGER: () => t("scouting.tier.CHALLENGER"),
  GRANDMASTER: () => t("scouting.tier.GRANDMASTER"),
  MASTER: () => t("scouting.tier.MASTER")
}

const Tiles = (h: Html.H<Msg>, o: {
  readonly d: ApiPlayerDetail
  readonly role: Role
  readonly champion: string
  readonly period: string
  readonly ratings: ReadonlyArray<ApiRatingInfo>
  readonly catalog: ReadonlyArray<ApiMetric>
  readonly championNames: ChampionNames
}) => {
  const card = profileOf(o.d, o.role).card
  return StatTiles(h).children(
    RatingTiles(h, {
      d: o.d,
      champion: o.champion,
      ratings: o.ratings,
      catalog: o.catalog,
      key: o.d.puuid,
      championNames: o.championNames
    }),
    StatTile(h, {
      key: "rank",
      label: t("player.stat.rank"),
      ...(isTopTier(card.tier)
        ? { value: t("rank.lp", { lp: num(card.lp) }), note: TOP_TIER_NAMES[card.tier]?.() ?? rankLabel(card.tier) }
        : { value: rankLabel(card.tier, card.division), note: t("rank.lp", { lp: num(card.lp) }) })
    }),
    StatTile(h, {
      key: "games",
      label: t("player.stat.games"),
      value: num(o.d.games),
      note: t("scouting.period.n", { n: o.period })
    }),
    StatTile(h, { key: "winrate", label: t("player.stat.winrate"), value: `${num(o.d.winrate * 100, 1)}%` })
  )
}

// ---- The filter bar ------------------------------------------------------------------------------

const Filters = (h: Html.H<Msg>, o: {
  readonly d: ApiPlayerDetail
  readonly role: Role
  readonly champion: string
  readonly period: string
  readonly championNames: ChampionNames
}) => {
  const roles = rolesOf(o.d.roles, o.d.main_role)
  const mainRole = roleOf(o.d, "")
  const chips = [
    ...(o.role !== mainRole
      ? [{
        key: "role",
        name: t("player.role"),
        value: roleLabel(o.role),
        onRemove: Msg.ClearedRole()
      }]
      : []),
    ...(o.champion !== ""
      ? [{
        key: "champion",
        name: t("player.champion"),
        value: championDisplayName(o.champion, o.championNames),
        onRemove: Msg.PickedChampion({ value: "" })
      }]
      : [])
  ]
  return FilterBar(h, {
    key: "player",
    period: Segmented(h, {
      label: t("scouting.period"),
      size: "sm",
      value: o.period,
      options: PERIODS.map((p) => ({ value: p, label: t("scouting.period.n", { n: p }) })),
      onPick: (value) => Msg.PickedPeriod({ value })
    }),
    role: roles.length > 1 && Segmented(h, {
      label: t("player.role"),
      size: "sm",
      value: o.role,
      options: roles.map((r) => ({ value: r, label: roleLabel(r) })),
      onPick: (value) => Msg.PickedRole({ value })
    }),
    champion: Select(h, {
      key: "champion-filter",
      label: t("player.champion"),
      size: "sm",
      value: o.champion,
      items: [
        { value: "", label: t("player.allChampions") },
        ...[...o.d.champions].sort((a, b) => b.games - a.games).map((c) => ({
          value: c.champion_name,
          label: championDisplayName(c.champion_name, o.championNames, c.champion_id),
          hint: t("player.games", { n: num(c.games) }),
          icon: championIconUrl(c.champion_id)
        }))
      ],
      onPick: (value) => Msg.PickedChampion({ value })
    }),
    chips,
    onClear: Msg.ClearedFilters()
  })
}

// ---- The profile ---------------------------------------------------------------------------------

const briefBar = (h: Html.H<Msg>, x: ReturnType<typeof ranked>[number]) =>
  PercentileBar(h, { label: x.e.m.label, value: x.pct, detail: valueText(x.e.s.avg_value, x.e.m.unit) }).key(
    x.e.m.metric
  )

const Pizza = (h: Html.H<Msg>, o: {
  readonly name: string
  readonly entries: ReturnType<typeof entriesOf>
  readonly categories: ReadonlyArray<ApiCategory>
  readonly key: string
}) => {
  const series = overviewSeries(o.name, o.entries, o.categories)
  return Panel(h, {
    title: t("player.keyMetrics"),
    children: [
      series.values.length < 3
        ? EmptyState(h, {
          icon: "chart",
          title: t("player.notEnough.title"),
          text: t("player.notEnough.text", { min: num(MIN_GAMES) })
        })
        : PizzaChart(h, { key: `pizza-${o.key}`, series, id: "pz" })
    ]
  })
}

/** The best and the worst metrics, as percentile bars. */
const InBrief = (h: Html.H<Msg>, entries: ReturnType<typeof entriesOf>) => {
  const all = ranked(entries)
  const n = Math.min(BRIEF, Math.floor(all.length / 2))
  return Panel(h, {
    title: t("player.inBrief"),
    children: [
      n === 0
        ? Text(h, { tone: "faint" }).children(t("player.none"))
        : h.div.class("pl-brief").children(
          h.div.class("pl-brief-col").children(
            h.h4.class("ui-panel-title").children(t("player.inBrief.best")),
            all.slice(0, n).map((x) => briefBar(h, x))
          ),
          h.div.class("pl-brief-col").children(
            h.h4.class("ui-panel-title").children(t("player.inBrief.worst")),
            all.slice(-n).reverse().map((x) => briefBar(h, x))
          )
        )
    ]
  })
}

// ---- The champions -------------------------------------------------------------------------------

/** The flagship metrics shown for every champion: one per category, the first of the catalog. */
const poolMetrics = (catalog: ReadonlyArray<ApiMetric>, categories: ReadonlyArray<ApiCategory>) =>
  categories.flatMap((c) =>
    catalog.filter((m) => m.featured && m.category === c.id && m.direction !== "none").slice(0, 1)
  )
    .slice(0, POOL_METRICS)

const Champions = (h: Html.H<Msg>, o: {
  readonly d: ApiPlayerDetail
  readonly context: PlayerContext | undefined
  readonly catalog: ReadonlyArray<ApiMetric>
  readonly categories: ReadonlyArray<ApiCategory>
  readonly champion: string
  readonly all: boolean
  readonly ratings: ReadonlyArray<ApiRatingInfo>
  readonly championNames: ChampionNames
}) => {
  const metrics = poolMetrics(o.catalog, o.categories)
  const winrates = new Map((o.context?.champions ?? []).map((c) => [c.champion_id, c.winrate]))
  const name = defaultRating(o.ratings)
  const rated = new Map(
    (o.d.ratings ?? []).filter((r) => r.rating === name && r.champion !== null).map((r) => [r.champion, r])
  )
  const rating = rated.size === 0 ? undefined : name
  // One call gave the percentiles of every champion played enough (`champion_metrics`).
  const byChampion = new Map((o.d.champion_metrics ?? []).map((c) => [c.champion, c]))
  const list = [...o.d.champions].sort((a, b) => b.games - a.games)
  const rows = o.all ? list : list.slice(0, POOL_ROWS)
  return Panel(h, {
    title: t("player.champions"),
    children: list.length === 0
      ? [Text(h, { tone: "faint" }).children(t("player.none"))]
      : [
        ListRows(h, {
          label: t("player.champions"),
          columns: [
            { key: "c", label: t("player.col.champion"), grow: true },
            { key: "g", label: t("player.col.games"), align: "right" },
            { key: "w", label: t("player.col.winrate"), align: "right" },
            ...(rating === undefined
              ? []
              : [{ key: "r", label: t("player.col.rating"), align: "right" as const, wide: true }]),
            ...metrics.map((m, i) => ({
              key: m.metric,
              label: shortOf(m),
              title: m.label,
              align: "right" as const,
              wide: true,
              hideOnPhone: i >= 1
            }))
          ],
          rows: rows.map((c) => {
            const s = byChampion.get(c.champion_name)
            const wr = winrates.get(c.champion_id)
            const score = rated.get(c.champion_name)
            return {
              key: String(c.champion_id),
              // A line applies the champion filter (and a second click removes it).
              onPick: Msg.PickedChampion({ value: o.champion === c.champion_name ? "" : c.champion_name }),
              active: o.champion === c.champion_name,
              cells: [
                champion(h, c.champion_id, c.champion_name, o.championNames),
                num(c.games),
                wr === undefined ? "–" : `${num(wr * 100)}%`,
                ...(rating === undefined ? [] : [
                  score === undefined ? PercentileCell(h, null) : PercentileCell(h, score.score)
                ]),
                ...metrics.map((m) => {
                  const x = s?.metrics[m.metric]
                  return PercentileCell(h, x === undefined || s === undefined ? null : pctOf(x, s.games), false)
                })
              ]
            }
          })
        }),
        list.length > POOL_ROWS && Button(h, {
          size: "sm",
          label: o.all ? t("player.showFewer") : t("player.showAll", { n: list.length })
        }).on("click", Msg.ToggledPool())
      ]
  })
}

// ---- All the metrics -----------------------------------------------------------------------------

const AllMetrics = (
  h: Html.H<Msg>,
  entries: ReturnType<typeof entriesOf>,
  categories: ReadonlyArray<ApiCategory>
) =>
  Panel(h, {
    title: t("player.allMetrics"),
    children: [MetricGrid(h, {
      label: t("player.allMetrics"),
      columns: { value: t("player.col.value"), pct: t("player.col.percentile"), games: t("player.col.games") },
      groups: categories.flatMap((c) => {
        const es = entries.filter((e) => e.m.category === c.id)
        return es.length === 0 ? [] : [{
          key: c.id,
          label: c.label,
          rows: es.map((e) => ({
            key: e.m.metric,
            label: shortOf(e.m),
            title: `${e.m.label}: ${e.m.description}`,
            href: href(metricRoute(e.m.metric)),
            detail: { name: e.m.label, description: e.m.description },
            value: valueText(e.s.avg_value, e.m.unit),
            pct: e.pct,
            neutral: e.neutral,
            games: num(e.s.games),
            ...(e.s.stddev === null ? {} : { spread: spreadText(e.s.stddev, e.m.unit) })
          }))
        }]
      })
    })]
  })

// ---- The form ------------------------------------------------------------------------------------

const Duos = (
  h: Html.H<Msg>,
  o: { readonly context: PlayerContext; readonly tracked: ReadonlySet<string> }
) =>
  Panel(h, {
    title: t("player.duos"),
    children: [ListRows(h, {
      label: t("player.duos"),
      columns: [
        { key: "p", label: t("player.col.player"), grow: true },
        { key: "g", label: t("player.col.games"), align: "right" },
        { key: "w", label: t("player.col.winrate"), align: "right" }
      ],
      rows: o.context.duos.slice(0, 6).map((x) => {
        const id = splitId(x.riot_id)
        return {
          key: x.puuid,
          cells: [
            h.span.class("ui-player").children(
              h.span.class("ui-player-name").children(id.name),
              h.span.class("ui-player-tag").children(`#${id.tag}`)
            ),
            num(x.games),
            `${num(x.winrate * 100)}%`
          ],
          ...(o.tracked.has(x.puuid) ? { href: href(playerRoute(x.puuid)) } : {})
        }
      })
    })]
  })

const Lp = (h: Html.H<Msg>, o: {
  readonly points: ReadonlyArray<LpPoint>
  readonly period: string
}) => {
  const points = o.points
  const first = points[0]!
  const last = points[points.length - 1]!
  const peak = points.reduce((a, b) => (b.ladder > a.ladder ? b : a), first)
  const net = last.ladder - first.ladder
  const since = o.period === PERIODS[PERIODS.length - 1] ? undefined : Date.now() - Number(o.period) * 86_400_000
  return Panel(h, {
    title: t("player.lp"),
    children: [
      h.div.class("pl-lp-stats").children(
        Stat(h, {
          label: t("player.lp.now"),
          value: rankAt(last),
          unit: t("player.lp.unit"),
          delta: net,
          deltaDecimals: 0,
          deltaLabel: t("player.lp.period", { n: o.period })
        }),
        Stat(h, {
          label: t("player.lp.peak"),
          value: rankAt(peak),
          unit: t("player.lp.unit")
        })
      ),
      LpCurve(h, {
        points,
        key: `lp-${o.period}`,
        ...(since === undefined ? {} : { since })
      })
    ]
  })
}

const lpDelta = (h: Html.H<Msg>, v: number | null | undefined) =>
  v === null || v === undefined
    ? h.span.class("mono pl-lp-cell").children("–")
    : h.span.class(`mono pl-lp-cell ${v >= 0 ? "up" : "down"}`).children(`${v > 0 ? "+" : ""}${num(v)}`)

const Recent = (h: Html.H<Msg>, d: ApiPlayerDetail, more: boolean, championNames: ChampionNames) => {
  const withLp = d.recent_games.some((g) => g.lp_delta !== null && g.lp_delta !== undefined)
  return Panel(h, {
    title: t("player.recent", { wins: d.recent_games.filter((g) => g.win).length, n: d.recent_games.length }),
    children: d.recent_games.length === 0
      ? [Text(h, { tone: "faint" }).children(t("player.none"))]
      : [
        ListRows(h, {
          label: t("player.recent.label"),
          columns: [
            { key: "c", label: t("player.col.champion"), grow: true },
            { key: "k", label: t("player.col.kda"), align: "right" },
            { key: "r", label: t("player.col.result"), align: "right" },
            ...(withLp ? [{ key: "lp", label: t("player.col.lp"), align: "right" as const }] : []),
            { key: "d", label: t("player.col.date"), align: "right" }
          ],
          rows: (more ? d.recent_games : d.recent_games.slice(0, GAMES)).map((g) => ({
            key: g.match_id,
            cells: [
              champion(h, g.champion_id, g.champion_name, championNames),
              KDA(h, { k: g.kills, d: g.deaths, a: g.assists }),
              WinLoss(h, g.win),
              ...(withLp ? [lpDelta(h, g.lp_delta)] : []),
              date(parseUtc(g.game_start), { month: "short", day: "numeric" })
            ]
          }))
        }),
        d.recent_games.length > GAMES && Button(h, {
          size: "sm",
          label: more ? t("player.showFewer") : t("player.showMore")
        }).on("click", Msg.ToggledGames())
      ]
  })
}

/** Last games on the left; duos then LP on the right. With neither, the games take the whole width. */
const Form = (h: Html.H<Msg>, o: {
  readonly d: ApiPlayerDetail
  readonly context: PlayerContext | undefined
  readonly tracked: ReadonlySet<string>
  readonly more: boolean
  readonly period: string
  readonly championNames: ChampionNames
}) => {
  const lp = o.context === undefined ? [] : lpPoints(o.context)
  const duos = o.context !== undefined && o.context.duos.length > 0
  const recent = Recent(h, o.d, o.more, o.championNames)
  return !duos && lp.length === 0
    ? recent
    : Split(h, { weight: "left" }).children(
      recent,
      h.div.class("ui-stack gap-md pl-fill").children(
        duos && Duos(h, { context: o.context!, tracked: o.tracked }),
        lp.length > 0 && Lp(h, { points: lp, period: o.period })
      )
    )
}

// ---- The screen ----------------------------------------------------------------------------------

export interface PlayerProps {
  readonly detail: ApiPlayerDetail
  /** The sheet for the filters that are on has not arrived: the previous one stays, dimmed. */
  readonly pending: boolean
  readonly context: PlayerContext | undefined
  readonly catalog: ReadonlyArray<ApiMetric>
  /** The metric categories, in display order. */
  readonly categories: ReadonlyArray<ApiCategory>
  readonly ratings: ReadonlyArray<ApiRatingInfo>
  readonly period: string
  readonly role: string
  readonly champion: string
  readonly poolAll: boolean
  readonly moreGames: boolean
  readonly exporting: boolean
  readonly tracked: ReadonlySet<string>
  /** On this browser's watchlist. */
  readonly watched: boolean
  readonly championNames: ChampionNames
}

/** What every block of the sheet receives. */
export interface Sheet {
  readonly h: Html.H<Msg>
  readonly o: PlayerProps
  readonly d: ApiPlayerDetail
  /** The role shown (the filter's, else the player's main role). */
  readonly role: Role
  readonly p: ReturnType<typeof profileOf>
  /** Every metric of the catalog with the player's value and percentile. */
  readonly entries: ReturnType<typeof entriesOf>
  /** `name#tag`. */
  readonly full: string
}

/**
 * The blocks of the sheet, top to bottom, under its header. To change the sheet, reorder, remove or add an entry: a
 * block is a function of the `Sheet` (see `docs/GUIDE.md`, "Change the screens").
 */
export const PLAYER_BLOCKS: ReadonlyArray<
  { readonly key: string; readonly view: (s: Sheet) => View.Children<Msg, never>[number] }
> = [
  {
    key: "filters",
    view: ({ d, h, o, role }) =>
      Filters(h, { d, role, champion: o.champion, period: o.period, championNames: o.championNames })
  },
  {
    key: "tiles",
    view: ({ d, h, o, role }) =>
      Tiles(h, {
        d,
        role,
        champion: o.champion,
        period: o.period,
        ratings: o.ratings,
        catalog: o.catalog,
        championNames: o.championNames
      })
  },
  {
    key: "profile",
    view: ({ d, entries, full, h, o, role }) =>
      Split(h, { weight: "even" }).children(
        Pizza(h, {
          name: full,
          entries,
          categories: o.categories,
          key: `${d.puuid}-${role}-${o.champion}-${o.period}`
        }),
        InBrief(h, entries)
      )
  },
  {
    key: "champions",
    view: ({ d, h, o }) =>
      Champions(h, {
        d,
        context: o.context,
        catalog: o.catalog,
        categories: o.categories,
        champion: o.champion,
        all: o.poolAll,
        ratings: o.ratings,
        championNames: o.championNames
      })
  },
  { key: "metrics", view: ({ entries, h, o }) => AllMetrics(h, entries, o.categories) },
  {
    key: "form",
    view: ({ d, h, o }) =>
      Form(h, {
        d,
        context: o.context,
        tracked: o.tracked,
        more: o.moreGames,
        period: o.period,
        championNames: o.championNames
      })
  }
]

const PlayerScreen = (h: Html.H<Msg>, o: PlayerProps) => {
  const d = o.detail
  const role = roleOf(d, o.role)
  const p = profileOf(d, role)
  const entries = entriesOf(o.catalog, d.metrics)
  const full = `${p.name}#${p.tag}`
  const sheet: Sheet = { h, o, d, role, p, entries, full }

  return [
    h.div.class(o.pending ? "pl pending" : "pl").children(
      h.header.class("app-head").children(
        RankCrest(h, p.card.tier, { size: 56 }),
        h.div.class("app-head-main").children(
          h.h1.children(p.name, h.span.class("ui-player-tag").children(`#${p.tag}`)),
          h.div.class("app-head-meta").children(RoleIcon(h, toRole(d.main_role) ?? role, { showLabel: true }))
        ),
        h.div.class("app-head-actions").children(
          Button(h, {
            icon: "star",
            label: o.watched ? t("player.watching") : t("player.watch"),
            pressed: o.watched,
            className: "pl-watch"
          }).on("click", Msg.ToggledWatch({ puuid: d.puuid, riotId: d.riot_id })),
          Button(h, { variant: "primary", icon: "compare", label: t("player.compare") }).on(
            "click",
            Msg.OpenedCompare()
          ),
          Button(h, { icon: "download", label: t("player.export") }).on("click", Msg.OpenedExport())
        )
      ),
      ...PLAYER_BLOCKS.map((block) => block.view(sheet))
    ),
    Dialog(h, {
      key: "export",
      open: o.exporting,
      title: t("player.export.title"),
      onClose: Msg.ClosedExport(),
      children: () => [
        h.div.class("app-card").children(ShareCard(h, {
          id: "player-card",
          format: "square",
          label: t("player.card.label", { name: p.name }),
          header: PlayerHeader(p.card),
          footer: ContextFooter(roleLabel(role)),
          body: (box) => pizzaSvg(h, { series: overviewSeries(full, entries, o.categories), id: "pzc" }, noHover, box)
        })),
        ExportPngButton(h, {
          key: "export-player",
          props: { target: "player-card", filename: `pinkward-${p.name}.png` }
        })
      ]
    })
  ]
}

// ---- The component -------------------------------------------------------------------------------

const Events = UiSchema.TaggedEnum({
  PickedPeriod: { value: Schema.String },
  ToggledWatch: { puuid: Schema.String, riotId: Schema.String },
  OpenedCompare: {},
  /** The player's Riot ID, once the sheet has it (the breadcrumb). */
  Named: { puuid: Schema.String, riotId: Schema.String },
  /** The sheet left its first state (a filter, a list unfolded): opening it again starts afresh. */
  Touched: {}
})

const Props = Schema.Struct({
  id: Schema.String,
  period: Schema.String,
  /** On screen: it loads only then (else it is parked or drawn ahead, see `App.ts`). */
  active: Schema.Boolean,
  catalog: Schema.NullOr(Catalog),
  ratings: Schema.Array(ApiRatingInfo),
  championNames: typed<ChampionNames>(),
  /** The most played players: the duos among them are links. */
  directory: Schema.Array(ApiPlayer),
  watched: Schema.Boolean
})
type Props = typeof Props.Type

const Model = Schema.Struct({
  role: Schema.String,
  champion: Schema.String,
  poolAll: Schema.Boolean,
  moreGames: Schema.Boolean,
  exporting: Schema.Boolean,
  /** The last sheet and context loaded, and what they answer for: they stay (dimmed) while the next one loads. */
  detail: Schema.NullOr(ApiPlayerDetail),
  detailKey: Schema.String,
  context: Schema.NullOr(PlayerContext),
  contextKey: Schema.String,
  error: Schema.NullOr(ApiError),
  attempt: Schema.Number
})
type Model = typeof Model.Type

// The segmented control holds the interface's roles (`BOT`); the API takes Riot's (`BOTTOM`).
const query = (p: Props, m: { readonly role: string; readonly champion: string }) => ({
  period: p.period,
  role: (API_ROLE as Readonly<Record<string, string>>)[m.role] ?? m.role,
  champion: m.champion
})
const detailKeyOf = (p: Props, m: { readonly role: string; readonly champion: string }) =>
  `${p.id}|${p.period}|${m.role}|${m.champion}`

const trackedCache = new WeakMap<object, ReadonlySet<string>>()
const trackedOf = (directory: Props["directory"]) => {
  let set = trackedCache.get(directory)
  if (set === undefined) {
    trackedCache.set(
      directory,
      set = new Set(directory.filter((p) => p.tracked).map((p) => p.puuid))
    )
  }
  return set
}

// The sheet as `h.lazy` builds it: from its inputs only, so that a parked sheet whose inputs did not change is neither
// built nor patched.
const sheetView = (
  h: Html.H<Msg>,
  render: typeof PlayerScreen,
  detail: ApiPlayerDetail,
  pending: boolean,
  context: PlayerContext | undefined,
  catalog: Catalog,
  ratings: ReadonlyArray<ApiRatingInfo>,
  period: string,
  role: string,
  champion: string,
  poolAll: boolean,
  moreGames: boolean,
  exporting: boolean,
  tracked: ReadonlySet<string>,
  watched: boolean,
  championNames: ChampionNames
) =>
  h.div.class("app-page player").children(render(h, {
    detail,
    pending,
    context,
    catalog: catalog.metrics,
    categories: catalog.categories,
    ratings,
    period,
    role,
    champion,
    poolAll,
    moreGames,
    exporting,
    tracked,
    watched,
    championNames
  }))

const PlayerBase = Html.component({
  name: "PlayerSheet",
  props: Props,
  model: Model,
  message: Msg,
  events: Events,
  // The sheet comes from the cache: nothing worth writing in the browser's history.
  restore: false
}).make({
  init: ($) => {
    const p = $.props
    const fresh = { role: "", champion: "" }
    // A sheet already in the cache (drawn ahead, or seen before) shows at once.
    const detail = player(p.id, query(p, fresh)).peek()
    const context = playerContext(p.id, p.period).peek()
    return {
      ...fresh,
      poolAll: false,
      moreGames: false,
      exporting: false,
      detail: detail ?? null,
      detailKey: detail === undefined ? "" : detailKeyOf(p, fresh),
      context: context ?? null,
      contextKey: context === undefined ? "" : `${p.id}|${p.period}`,
      error: null,
      attempt: 0
    }
  },
  update: ($, msg) => {
    const p = $.props
    const m = $.model
    const touched = Events.Touched()
    switch (msg._tag) {
      case "LoadedDetail":
        return msg.key !== detailKeyOf(p, m) || (m.detail === msg.detail && m.detailKey === msg.key)
          ? m
          : $.set({ ...m, detail: msg.detail, detailKey: msg.key, error: null }).emit(
            Events.Named({ puuid: p.id, riotId: msg.detail.riot_id })
          )
      case "LoadedContext":
        return msg.key !== `${p.id}|${p.period}` || m.context === msg.context
          ? m
          : $.set({ ...m, context: msg.context, contextKey: msg.key })
      case "Failed":
        return $.set({ ...m, error: msg.error })
      case "Retried":
        return $.set({ ...m, error: null, attempt: m.attempt + 1 })
      case "PickedRole":
        return $.set({ ...m, role: msg.value, champion: "" }).emit(touched)
      case "PickedChampion":
        return $.set({ ...m, champion: msg.value }).emit(touched)
      case "ClearedRole":
        return $.set({ ...m, role: "" }).emit(touched)
      case "ClearedFilters":
        return $.set({ ...m, role: "", champion: "" }).emit(touched)
      case "PickedPeriod":
        return $.emit(Events.PickedPeriod({ value: msg.value }))
      case "ToggledPool":
        return $.set({ ...m, poolAll: !m.poolAll }).emit(touched)
      case "ToggledGames":
        return $.set({ ...m, moreGames: !m.moreGames }).emit(touched)
      case "ToggledWatch":
        return $.emit(Events.ToggledWatch({ puuid: msg.puuid, riotId: msg.riotId }))
      case "OpenedCompare":
        return $.emit(Events.OpenedCompare())
      case "OpenedExport":
        return $.set({ ...m, exporting: true }).emit(touched)
      case "ClosedExport":
        return $.set({ ...m, exporting: false })
    }
  },
  subscriptions: ({ model, props }) => {
    const p = props
    if (!p.active) return []
    const key = detailKeyOf(p, model)
    const failed = (error: ApiError) => Msg.Failed({ error })
    // Asked behind what is shown (stale-while-revalidate): the kept answer, then the server's when it changed.
    return [
      Subscription.make(
        "detail",
        [key, model.attempt],
        () => swr(player(p.id, query(p, model)), (detail) => Msg.LoadedDetail({ key, detail }), failed)
      ),
      Subscription.make("context", [p.id, p.period, model.attempt], () =>
        swr(
          playerContext(p.id, p.period),
          (context) => Msg.LoadedContext({ key: `${p.id}|${p.period}`, context }),
          failed
        ))
    ]
  },
  view: (h, m) => {
    const p = h.props
    if (m.error !== null) {
      return h.div.class("app-page error").children(
        ErrorState(h, { message: errorText(m.error), onRetry: Msg.Retried() })
      )
    }
    const key = detailKeyOf(p, m)
    const current = (m.detailKey === key ? m.detail : null) ?? player(p.id, query(p, m)).peek()
    // The sheet for the filters on has not arrived: the last one of this player stays, dimmed.
    const detail = current ?? m.detail
    const context = (m.contextKey === `${p.id}|${p.period}` ? m.context : null) ??
      playerContext(p.id, p.period).peek() ?? m.context
    return detail === null || detail === undefined || p.catalog === null
      ? h.div.class("app-page player").children(Skeleton(h, { lines: 6 }))
      : h.lazy(
        sheetView,
        PlayerScreen,
        detail,
        current === undefined,
        context ?? undefined,
        p.catalog,
        p.ratings,
        p.period,
        m.role,
        m.champion,
        m.poolAll,
        m.moreGames,
        m.exporting,
        trackedOf(p.directory),
        p.watched,
        p.championNames
      )
  }
})

export const PlayerSheet = PlayerBase
