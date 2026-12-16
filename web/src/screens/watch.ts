// Watchlist: "what moved for the players I follow since I last looked?" The players marked with the star, kept in
// this browser (`../data/watch.ts`), with their changes since the previous visit: games played, LP, rating, and the
// percentiles that moved the most. Over the longest period, where games add up.
import { Subscription, UiSchema } from "@effect/ui"
import { Html } from "@effect/ui/html"
import { Schema } from "effect"
import { type ApiMetric, ApiPlayer, Catalog, PERIODS, players, type PlayersQuery, swr } from "../data/api.ts"
import { shortOf, splitId, toDivision, toRole, toTier } from "../data/derive.ts"
import { ApiError, errorText } from "../data/errors.ts"
import { typed } from "../data/typed.ts"
import { type Changes, changesOf, idsOf, ladderLp, seenSince, type Watchlist } from "../data/watch.ts"
import { date, num, t } from "../i18n/index.ts"
import {
  Badge,
  Button,
  type Column,
  DataTable,
  Delta,
  ErrorState,
  FileButton,
  PercentileCell,
  PlayerCell,
  RankLabel,
  type Role,
  RoleIcon,
  roleLabel,
  Text,
  type Tier
} from "../ui/index.ts"
import { watchStar } from "./scouting.ts"

const Msg = UiSchema.TaggedEnum({
  Loaded: { key: Schema.String, players: Schema.Array(ApiPlayer) },
  Failed: { error: ApiError },
  Retried: {},
  MarkedSeen: {},
  ExportedWatch: {},
  PickedImport: { file: Schema.instanceOf(File) },
  OpenedRow: { id: Schema.String },
  HoveredRow: { id: Schema.String },
  ToggledWatch: { puuid: Schema.String, riotId: Schema.String },
  Ignored: {}
})
type Msg = typeof Msg.Type

interface WatchRow {
  readonly id: string
  readonly name: string
  readonly tag: string
  readonly watched: true
  /** Undefined: the API has no game of this player (only the Riot ID kept with the list is known). */
  readonly p: ApiPlayer | undefined
  readonly role: Role | undefined
  readonly tier: Tier | undefined
  readonly division: 1 | 2 | 3 | 4 | undefined
  readonly c: Changes | undefined
}

const rank = (h: Html.H<Msg>, r: WatchRow) =>
  r.p === undefined
    ? "–"
    : RankLabel(h, {
      tier: toTier(r.p.tier),
      ...(r.division === undefined ? {} : { division: r.division }),
      lp: r.p.league_points ?? 0
    })

/** The LP and the games since the last visit, in a few characters (under the name on a phone, too). */
const sinceLine = (h: Html.H<Msg>, c: Changes | undefined) =>
  c === undefined || c.fresh
    ? false
    : [
      c.games > 0 && Delta(h, c.games, { unit: ` ${t("watch.unit.games")}` }),
      c.lp !== null && c.lp !== 0 && Delta(h, c.lp, { unit: ` ${t("player.lp.unit")}` })
    ]

const moves = (h: Html.H<Msg>, r: WatchRow, label: (metric: string) => string) => {
  if (r.p === undefined) return Text(h, { tone: "faint" }).children(t("watch.noGames"))
  const c = r.c!
  if (c.fresh) return Badge(h, t("watch.new"), { outline: true })
  const parts = [
    c.roleFrom !== null && Text(h, { tone: "faint" }).children(
      t("watch.roleFrom", { role: roleOrDash(toRole(c.roleFrom)) })
    ),
    ...c.moves.map((m) => Delta(h, m.after - m.before, { label: label(m.metric) }))
  ].filter(Boolean)
  return parts.length === 0
    ? Text(h, { tone: "faint" }).children(c.games === 0 ? t("watch.calm") : t("watch.steady"))
    : h.span.class("wl-moves").children(parts)
}

const roleOrDash = (r: Role | undefined) => r === undefined ? "–" : roleLabel(r)

const columns = (catalog: ReadonlyArray<ApiMetric>, rating: string): ReadonlyArray<Column<WatchRow>> => {
  const byMetric = new Map(catalog.map((m) => [m.metric, shortOf(m)]))
  const label = (metric: string) => byMetric.get(metric) ?? metric
  return [
    {
      key: "player",
      label: t("scouting.col.player"),
      width: 220,
      value: (r) => r.name.toLowerCase(),
      render: (h, r, act) =>
        h.span.class("sc-player").children(
          PlayerCell(h, {
            name: r.name,
            tag: r.tag,
            tier: r.tier,
            sub: h.span.class("ui-phone-only").children(sinceLine(h, r.c))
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
    {
      key: "lp",
      label: t("scouting.col.lp"),
      width: 150,
      align: "right",
      descFirst: true,
      hideOnPhone: true,
      value: (r) => r.p === undefined ? null : ladderLp(r.p.tier, r.p.rank, r.p.league_points),
      render: (h, r) => rank(h, r)
    },
    {
      key: "lp_delta",
      label: t("watch.col.lp"),
      width: 88,
      align: "right",
      descFirst: true,
      hideOnPhone: true,
      value: (r) => r.c?.lp ?? null,
      render: (h, r) => r.c === undefined || r.c.fresh || r.c.lp === null ? "–" : Delta(h, r.c.lp)
    },
    {
      key: "games",
      label: t("watch.col.games"),
      width: 88,
      align: "right",
      descFirst: true,
      slim: true,
      value: (r) => r.c === undefined || r.c.fresh ? null : r.c.games,
      render: (h, r) =>
        r.c === undefined || r.c.fresh
          ? "–"
          : r.c.games === 0
          ? Text(h, { tone: "faint" }).children("0")
          : Delta(h, r.c.games)
    },
    {
      key: "rating",
      label: t("scouting.col.rating"),
      width: 80,
      align: "right",
      descFirst: true,
      slim: true,
      value: (r) => r.p?.ratings?.[rating] ?? null,
      render: (h, r) => PercentileCell(h, r.p?.ratings?.[rating] ?? null)
    },
    {
      key: "rating_delta",
      label: t("watch.col.rating"),
      width: 96,
      align: "right",
      descFirst: true,
      hideOnPhone: true,
      value: (r) => r.c?.rating ?? null,
      render: (h, r) => r.c === undefined || r.c.rating === null ? "–" : Delta(h, r.c.rating, { decimals: 1 })
    },
    {
      key: "moves",
      label: t("watch.col.moves"),
      width: 340,
      hideOnPhone: true,
      value: (r) =>
        r.c === undefined || r.c.moves.length === 0 ? null : Math.abs(r.c.moves[0]!.after - r.c.moves[0]!.before),
      render: (h, r) => moves(h, r, label)
    }
  ]
}

const rowsOf = (list: Watchlist, players: ReadonlyArray<ApiPlayer>, rating: string, keep: (m: string) => boolean) => {
  const by = new Map(players.map((p) => [p.puuid, p]))
  return list.map((w): WatchRow => {
    const p = by.get(w.puuid)
    return {
      id: w.puuid,
      ...splitId(p?.riot_id ?? w.riot_id),
      watched: true,
      p,
      role: toRole(p?.main_role),
      tier: p === undefined ? undefined : toTier(p.tier),
      division: p === undefined ? undefined : toDivision(p),
      c: p === undefined ? undefined : changesOf(w, p, rating, keep)
    }
  })
}

const WatchScreen = (h: Html.H<Msg>, o: {
  readonly list: Watchlist
  /** The watched players the API has games of; null until the first answer. */
  readonly players: ReadonlyArray<ApiPlayer> | null
  readonly catalog: ReadonlyArray<ApiMetric>
  readonly rating: string
}) => {
  const since = seenSince(o.list)
  // A metric with no good side has no "better": its moves are not news.
  const graded = new Set(o.catalog.filter((m) => m.direction !== "none").map((m) => m.metric))
  const rows = rowsOf(o.list, o.players ?? [], o.rating, (m) => graded.has(m))
  const byId = new Map(rows.map((r) => [r.id, r]))
  const unseen = o.list.some((w) => w.last !== undefined && w.last.at !== w.seen?.at)
  return [
    h.header.class("app-head").children(
      h.div.class("app-head-main").children(
        h.h1.children(t("watch.title"), Badge(h, num(o.list.length), { count: true })),
        o.list.length > 0 && h.div.class("app-head-meta").children(
          Text(h, { tone: "faint" }).children(
            since === undefined
              ? t("watch.sinceNone")
              : t("watch.since", { date: date(since, { dateStyle: "medium", timeStyle: "short" }) })
          )
        )
      ),
      h.div.class("app-head-actions").children(
        Button(h, { icon: "check", label: t("watch.seen"), disabled: !unseen }).on("click", Msg.MarkedSeen()),
        Button(h, { icon: "download", label: t("watch.export"), disabled: o.list.length === 0 }).on(
          "click",
          Msg.ExportedWatch()
        ),
        FileButton(h, {
          icon: "upload",
          label: t("watch.import"),
          accept: "application/json,.json",
          onFile: (file) => Msg.PickedImport({ file })
        })
      )
    ),
    DataTable(h, {
      key: `watch-${o.rating}`,
      label: t("watch.table"),
      columns: columns(o.catalog, o.rating),
      rows,
      loading: o.players === null && o.list.length > 0,
      openOnClick: true,
      initialSort: { key: "games", desc: true },
      onOpen: (id) => Msg.OpenedRow({ id }),
      onHover: (id) => Msg.HoveredRow({ id }),
      onAction: (id, action) => {
        const r = action === "watch" ? byId.get(id) : undefined
        return r === undefined ? Msg.Ignored() : Msg.ToggledWatch({ puuid: r.id, riotId: `${r.name}#${r.tag}` })
      },
      emptyTitle: t("watch.empty.title"),
      emptyText: t("watch.empty.text")
    })
  ]
}

// ---- The component -------------------------------------------------------------------------------

/** The most players the screen asks for at once (the API's page limit). */
const WATCH_MAX = 500
/** The period the changes are measured over: the longest, where games add up. */
const LONGEST = PERIODS[PERIODS.length - 1]!

/** The watched players, over the longest period. */
export const watchQuery = (ids: string): PlayersQuery => ({
  period: LONGEST,
  role: "",
  q: "",
  tracked: false,
  champion: "",
  tier: "",
  lp_min: "",
  lp_max: "",
  sort: "lp",
  dir: "desc",
  limit: WATCH_MAX,
  offset: 0,
  ids
})

const Events = UiSchema.TaggedEnum({
  Opened: { id: Schema.String },
  Hovered: { id: Schema.String },
  ToggledWatch: { puuid: Schema.String, riotId: Schema.String },
  MarkedSeen: {},
  Exported: {},
  PickedImport: { file: Schema.instanceOf(File) },
  /** The rows on screen: what the next visit measures from. */
  Observed: { players: Schema.Array(ApiPlayer) }
})

const Props = Schema.Struct({
  list: typed<Watchlist>(),
  catalog: Schema.NullOr(Catalog),
  rating: Schema.String,
  /** On screen: it loads only then. */
  active: Schema.Boolean
})
type Props = typeof Props.Type

const Model = Schema.Struct({
  /** The rows of the watched players the API has games of, and the list they answer (`idsOf`). */
  players: Schema.NullOr(Schema.Array(ApiPlayer)),
  key: Schema.String,
  error: Schema.NullOr(ApiError),
  attempt: Schema.Number
})
type Model = typeof Model.Type

const watchView = (
  h: Html.H<Msg>,
  list: Watchlist,
  rows: ReadonlyArray<ApiPlayer> | null,
  catalog: Catalog | null,
  rating: string
) =>
  h.div.class("app-page watch fill").children(
    WatchScreen(h, { list, players: rows, catalog: catalog?.metrics ?? [], rating })
  )

export const WatchPage = Html.component({
  name: "Watchlist",
  props: Props,
  model: Model,
  message: Msg,
  events: Events,
  restore: false
}).make({
  init: () => ({ players: null, key: "", error: null, attempt: 0 }),
  update: ($, msg) => {
    const m = $.model
    switch (msg._tag) {
      case "Loaded":
        if (msg.key !== idsOf($.props.list) || msg.players === m.players) return m
        return $.set({ ...m, players: msg.players, key: msg.key, error: null })
          .emit(Events.Observed({ players: msg.players }))
      case "Failed":
        return $.set({ ...m, error: msg.error })
      case "Retried":
        return $.set({ ...m, error: null, attempt: m.attempt + 1 })
      case "MarkedSeen":
        return $.emit(Events.MarkedSeen())
      case "ExportedWatch":
        return $.emit(Events.Exported())
      case "PickedImport":
        return $.emit(Events.PickedImport({ file: msg.file }))
      case "OpenedRow":
        return $.emit(Events.Opened({ id: msg.id }))
      case "HoveredRow":
        return $.emit(Events.Hovered({ id: msg.id }))
      case "ToggledWatch":
        return $.emit(Events.ToggledWatch({ puuid: msg.puuid, riotId: msg.riotId }))
      case "Ignored":
        return m
    }
  },
  subscriptions: ({ model, props }) => {
    const p = props
    const ids = idsOf(p.list)
    // Nothing to ask for an empty list. A player added comes with no row: the list's key changes, it is asked again.
    return !p.active || p.list.length === 0 ? [] : [
      Subscription.make("rows", [ids, model.attempt], () =>
        swr(
          players(watchQuery(ids)),
          (page) => Msg.Loaded({ key: ids, players: page.players }),
          (error) => Msg.Failed({ error })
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
    // The rows of the list on screen; a player removed just goes (the rows are filtered by the list).
    const rows = m.players ?? players(watchQuery(idsOf(p.list))).peek()?.players ?? null
    return h.lazy(watchView, p.list, rows, p.catalog, p.rating)
  }
})
