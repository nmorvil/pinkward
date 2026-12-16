// Home (prototype): "what is notable right now?" The best players by rating in each role, the players whose rating
// rose over 7 days against 30 days, the leaders of four featured metrics, and the watchlist's recent moves. Every row
// opens the player's sheet, every block its full view.
import { Subscription, UiSchema } from "@effect/ui"
import { Html } from "@effect/ui/html"
import { Schema } from "effect"
import { type ApiMetric, ApiPlayer, ApiRatingInfo, Catalog, players, swr } from "../data/api.ts"
import { defaultRating, shortOf, splitId, toRole, toTier } from "../data/derive.ts"
import { ApiError, errorText } from "../data/errors.ts"
import {
  featuredHomeMetrics,
  HOME_PERIOD,
  HOME_WEEK,
  leadersQuery,
  metricLeadersQuery,
  type Mover,
  moversResource,
  watchedQuery,
  watchHomeRows
} from "../data/home.ts"
import { idsOf, type Watchlist } from "../data/watch.ts"
import { num, t } from "../i18n/index.ts"
import {
  Badge,
  Delta,
  ErrorState,
  Icon,
  LinkButton,
  ListRows,
  Panel,
  PercentileCell,
  PlayerCell,
  RoleIcon,
  roleLabel,
  ROLES,
  Skeleton,
  Split,
  Text
} from "../ui/index.ts"
import { typed } from "../ui/typed.ts"
import { EXPLORE, FRESH_TABLE, href, metricRoute, playerRoute, tableAddress, WATCH } from "./routes.ts"
import "./home.css"

const Msg = UiSchema.TaggedEnum({
  LoadedLeaders: { role: Schema.String, players: Schema.Array(ApiPlayer) },
  LoadedMovers: { rows: typed<ReadonlyArray<Mover>>() },
  LoadedFeatured: { metric: Schema.String, players: Schema.Array(ApiPlayer) },
  LoadedWatch: { key: Schema.String, players: Schema.Array(ApiPlayer) },
  Failed: { error: ApiError },
  Retried: {},
  OpenedRow: { id: Schema.String }
})
type Msg = typeof Msg.Type

const Events = UiSchema.TaggedEnum({ Opened: { id: Schema.String } })

const Props = Schema.Struct({
  catalog: Schema.NullOr(Catalog),
  ratings: Schema.Array(ApiRatingInfo),
  watch: typed<Watchlist>()
})
type Props = typeof Props.Type

const Model = Schema.Struct({
  leaders: typed<Readonly<Record<string, ReadonlyArray<ApiPlayer>>>>(),
  movers: Schema.NullOr(typed<ReadonlyArray<Mover>>()),
  featured: typed<Readonly<Record<string, ReadonlyArray<ApiPlayer>>>>(),
  watchPlayers: Schema.NullOr(Schema.Array(ApiPlayer)),
  watchKey: Schema.String,
  error: Schema.NullOr(ApiError),
  attempt: Schema.Number
})
type Model = typeof Model.Type

// ---- Rows and blocks -----------------------------------------------------------------------------

const moreLink = <M>(h: Html.H<M>, href: string, label?: string) =>
  h.a.class("home-more").attr("href", href).children(
    label ?? t("home.viewAll"),
    Icon(h, "arrow-right", { size: 12 })
  )

const player = (h: Html.H<Msg>, p: ApiPlayer, withRole: boolean) => {
  const { name, tag } = splitId(p.riot_id)
  const role = toRole(p.main_role)
  return PlayerCell(h, {
    name,
    tag,
    tier: toTier(p.tier),
    ...(withRole && role !== undefined ? { role } : {})
  })
}

const leaderRow = (h: Html.H<Msg>, p: ApiPlayer, rating: string) =>
  h.a.key(p.puuid).class("home-player-row").attr("href", href(playerRoute(p.puuid))).children(
    player(h, p, false),
    PercentileCell(h, p.ratings?.[rating] ?? null)
  )

const leadersPanel = (
  h: Html.H<Msg>,
  o: {
    readonly leaders: Readonly<Record<string, ReadonlyArray<ApiPlayer>>>
    readonly rating: string
    readonly ratingLabel: string
    readonly ratings: ReadonlyArray<ApiRatingInfo>
  }
) =>
  Panel(h, {
    title: t("home.leaders.title", { rating: o.ratingLabel }),
    action: moreLink(
      h,
      href(tableAddress({ ...FRESH_TABLE, sort: `rating:${o.rating}` }, HOME_PERIOD, o.ratings))
    ),
    children: h.div.class("home-roles").children(
      ROLES.map((role) => {
        const rows = o.leaders[role.role]
        const roleHref = href(
          tableAddress(
            { ...FRESH_TABLE, sort: `rating:${o.rating}`, filters: [`role=${role.role}`] },
            HOME_PERIOD,
            o.ratings
          )
        )
        return h.section.key(role.role).class("home-role").children(
          h.header.class("home-role-head").children(
            RoleIcon(h, role.role, { size: 14, showLabel: true }),
            h.a.class("home-more icon-only").attr("href", roleHref).attr(
              "aria-label",
              t("home.roleAll", { role: roleLabel(role.role) })
            ).children(Icon(h, "arrow-right", { size: 12 }))
          ),
          rows === undefined
            ? Skeleton(h, { lines: 3 })
            : rows.length === 0
            ? Text(h, { tone: "faint" }).children(t("home.none"))
            : rows.map((p) => leaderRow(h, p, o.rating))
        )
      })
    )
  })

const moversPanel = (
  h: Html.H<Msg>,
  o: {
    readonly movers: ReadonlyArray<Mover> | null
    readonly rating: string
    readonly ratings: ReadonlyArray<ApiRatingInfo>
  }
) =>
  Panel(h, {
    title: t("home.movers.title", {
      week: t("scouting.period.n", { n: HOME_WEEK }),
      month: t("scouting.period.n", { n: HOME_PERIOD })
    }),
    action: moreLink(h, href(tableAddress({ ...FRESH_TABLE, sort: `rating:${o.rating}` }, HOME_WEEK, o.ratings))),
    children: o.movers === null
      ? Skeleton(h, { lines: 5 })
      : o.movers.length === 0
      ? Text(h, { tone: "faint" }).children(t("home.movers.empty"))
      : ListRows(h, {
        label: t("home.movers.title", {
          week: t("scouting.period.n", { n: HOME_WEEK }),
          month: t("scouting.period.n", { n: HOME_PERIOD })
        }),
        columns: [
          { key: "player", label: t("scouting.col.player"), grow: true },
          { key: "week", label: t("home.col.week"), align: "right", wide: true, hideOnPhone: true },
          { key: "delta", label: t("home.col.delta"), align: "right" }
        ],
        rows: o.movers.map((m) => ({
          key: m.player.puuid,
          onPick: Msg.OpenedRow({ id: m.player.puuid }),
          cells: [
            player(h, m.player, true),
            PercentileCell(h, m.player.ratings?.[o.rating] ?? null),
            Delta(h, m.delta, { decimals: 1 })
          ]
        }))
      })
  })

const watchPanel = (
  h: Html.H<Msg>,
  o: {
    readonly list: Watchlist
    readonly rows: ReturnType<typeof watchHomeRows>
    readonly loading: boolean
    readonly catalog: ReadonlyArray<ApiMetric>
  }
) => {
  const labels = new Map(o.catalog.map((m) => [m.metric, shortOf(m)]))
  const label = (metric: string) => labels.get(metric) ?? metric
  return Panel(h, {
    title: t("app.watch"),
    action: h.span.class("home-actions").children(
      o.list.length > 0 && Badge(h, num(o.list.length), { count: true }),
      moreLink(h, href(WATCH))
    ),
    children: o.list.length === 0
      ? Text(h, { tone: "faint" }).children(t("watch.empty.title"))
      : o.loading
      ? Skeleton(h, { lines: 4 })
      : ListRows(h, {
        label: t("app.watch"),
        columns: [
          { key: "player", label: t("scouting.col.player"), grow: true },
          { key: "lp", label: t("watch.col.lp"), align: "right", hideOnPhone: true },
          { key: "rating", label: t("watch.col.rating"), align: "right", hideOnPhone: true },
          { key: "moves", label: t("watch.col.moves"), align: "right", hideOnPhone: true }
        ],
        rows: o.rows.map((r) => {
          const p = r.player
          const c = r.changes
          const { name, tag } = splitId(p?.riot_id ?? r.watched.riot_id)
          const role = toRole(p?.main_role)
          const since = c === undefined || c.fresh
            ? c?.fresh === true ? Badge(h, t("watch.new"), { outline: true }) : false
            : [
              c.games > 0 && Delta(h, c.games, { unit: ` ${t("watch.unit.games")}` }),
              c.lp !== null && c.lp !== 0 && Delta(h, c.lp, { unit: ` ${t("player.lp.unit")}` }),
              c.rating !== null && c.rating !== 0 && Delta(h, c.rating, { decimals: 1 })
            ].filter(Boolean)
          const sub = p === undefined
            ? false
            : since !== false && (Array.isArray(since) ? since.length > 0 : true)
            ? h.span.class("ui-phone-only").children(...(Array.isArray(since) ? since : [since]))
            : h.span.class("ui-phone-only").children(
              Text(h, { tone: "faint" }).children(c?.games === 0 ? t("watch.calm") : t("watch.steady"))
            )
          const moves = p === undefined
            ? Text(h, { tone: "faint" }).children(t("watch.noGames"))
            : c === undefined || c.fresh
            ? Badge(h, t("watch.new"), { outline: true })
            : c.moves.length === 0
            ? Text(h, { tone: "faint" }).children(c.games === 0 ? t("watch.calm") : t("watch.steady"))
            : h.span.class("home-moves").children(
              c.moves.slice(0, 2).map((m) => Delta(h, m.after - m.before, { label: label(m.metric) }))
            )
          return {
            key: r.watched.puuid,
            onPick: Msg.OpenedRow({ id: r.watched.puuid }),
            cells: [
              PlayerCell(h, {
                name,
                tag,
                ...(p === undefined
                  ? {}
                  : { tier: toTier(p.tier), ...(role === undefined ? {} : { role }) }),
                ...(sub === false ? {} : { sub })
              }),
              c === undefined || c.fresh || c.lp === null
                ? "–"
                : Delta(h, c.lp, { unit: ` ${t("player.lp.unit")}` }),
              c === undefined || c.rating === null ? "–" : Delta(h, c.rating, { decimals: 1 }),
              moves
            ]
          }
        })
      })
  })
}

const metricPanel = (
  h: Html.H<Msg>,
  o: { readonly metric: ApiMetric; readonly rows: ReadonlyArray<ApiPlayer> | undefined }
) =>
  Panel(h, {
    title: o.metric.label,
    action: moreLink(h, href(metricRoute(o.metric.metric))),
    children: o.rows === undefined
      ? Skeleton(h, { lines: 3 })
      : o.rows.length === 0
      ? Text(h, { tone: "faint" }).children(t("home.none"))
      : ListRows(h, {
        label: o.metric.label,
        columns: [
          { key: "player", label: t("scouting.col.player"), grow: true },
          { key: "pct", label: shortOf(o.metric), align: "right", wide: true }
        ],
        rows: o.rows.map((p) => ({
          key: p.puuid,
          onPick: Msg.OpenedRow({ id: p.puuid }),
          cells: [
            player(h, p, true),
            PercentileCell(h, p.percentiles[o.metric.metric] ?? null, o.metric.direction === "none")
          ]
        }))
      })
  })

const view = (
  h: Html.H<Msg>,
  props: Props,
  model: Model,
  rating: string,
  ratingLabel: string,
  catalog: Catalog,
  metrics: ReadonlyArray<ApiMetric>
) => {
  const watchIds = idsOf(props.watch)
  const watchLoading = props.watch.length > 0 &&
    (model.watchPlayers === null || model.watchKey !== watchIds)
  const graded = new Set(catalog.metrics.filter((m) => m.direction !== "none").map((m) => m.metric))
  const watchRows = watchHomeRows(props.watch, model.watchPlayers ?? [], rating, (m) => graded.has(m))
  return h.div.class("app-page home").children(
    h.header.class("app-head").children(
      h.div.class("app-head-main").children(
        h.h1.children(t("app.home")),
        h.div.class("app-head-meta").children(
          Text(h, { tone: "faint" }).children(
            t("home.meta", { rating: ratingLabel, period: t("scouting.period.n", { n: HOME_PERIOD }) })
          )
        )
      ),
      h.div.class("app-head-actions").children(
        LinkButton(h, href(EXPLORE), {
          size: "sm",
          variant: "ghost",
          icon: "chart",
          label: t("app.explore")
        })
      )
    ),
    leadersPanel(h, {
      leaders: model.leaders,
      rating,
      ratingLabel,
      ratings: props.ratings
    }),
    Split(h, { weight: "even" }).children(
      moversPanel(h, { movers: model.movers, rating, ratings: props.ratings }),
      watchPanel(h, { list: props.watch, rows: watchRows, loading: watchLoading, catalog: catalog.metrics })
    ),
    h.div.class("home-metrics").children(
      metrics.map((metric) =>
        h.div.key(metric.metric).class("home-metric").children(
          metricPanel(h, { metric, rows: model.featured[metric.metric] })
        )
      )
    )
  )
}

// ---- The component ------------------------------------------------------------------------------

export const HomePage = Html.component({
  name: "Home",
  props: Props,
  model: Model,
  message: Msg,
  events: Events,
  restore: false
}).make({
  init: () => ({
    leaders: {},
    movers: null,
    featured: {},
    watchPlayers: null,
    watchKey: "",
    error: null,
    attempt: 0
  }),
  update: ($, msg) => {
    const m = $.model
    switch (msg._tag) {
      case "LoadedLeaders":
        return $.set({ ...m, leaders: { ...m.leaders, [msg.role]: msg.players } })
      case "LoadedMovers":
        return m.movers === msg.rows ? m : $.set({ ...m, movers: msg.rows })
      case "LoadedFeatured":
        return $.set({ ...m, featured: { ...m.featured, [msg.metric]: msg.players } })
      case "LoadedWatch": {
        if (msg.key !== idsOf($.props.watch)) return m
        if (m.watchKey === msg.key && m.watchPlayers === msg.players) return m
        return $.set({ ...m, watchKey: msg.key, watchPlayers: msg.players })
      }
      case "Failed":
        return $.set({ ...m, error: msg.error })
      case "Retried":
        return $.set({ ...m, error: null, attempt: m.attempt + 1 })
      case "OpenedRow":
        return $.emit(Events.Opened({ id: msg.id }))
    }
  },
  subscriptions: ({ model, props }) => {
    const catalog = props.catalog
    const rating = defaultRating(props.ratings) ?? ""
    if (catalog === null || rating === "") return []
    const metrics = featuredHomeMetrics(catalog)
    const ids = idsOf(props.watch)
    const leaders = ROLES.map((role) =>
      Subscription.make(`home-leaders-${role.role}`, [role.role, rating, model.attempt], () =>
        swr(
          players(leadersQuery(role.role, rating)),
          (page) => Msg.LoadedLeaders({ role: role.role, players: page.players }),
          (error) => Msg.Failed({ error })
        ))
    )
    const featured = metrics.map((metric) =>
      Subscription.make(`home-metric-${metric.metric}`, [metric.metric, model.attempt], () =>
        swr(
          players(metricLeadersQuery(metric.metric)),
          (page) => Msg.LoadedFeatured({ metric: metric.metric, players: page.players }),
          (error) => Msg.Failed({ error })
        ))
    )
    const movers = Subscription.make("home-movers", [rating, model.attempt], () =>
      swr(
        moversResource(rating),
        (rows) => Msg.LoadedMovers({ rows }),
        (error) => Msg.Failed({ error })
      ))
    const watch = ids === "" ? [] : [
      Subscription.make("home-watch", [ids, rating, model.attempt], () =>
        swr(
          players(watchedQuery(ids)),
          (page) => Msg.LoadedWatch({ key: ids, players: page.players }),
          (error) => Msg.Failed({ error })
        ))
    ]
    return [...leaders, ...featured, movers, ...watch]
  },
  view: (h, model) => {
    const props = h.props
    if (model.error !== null) {
      return h.div.class("app-page error").children(
        ErrorState(h, { message: errorText(model.error), onRetry: Msg.Retried() })
      )
    }
    const rating = defaultRating(props.ratings) ?? ""
    const catalog = props.catalog
    const info = props.ratings.find((r) => r.rating === rating)
    if (catalog === null || rating === "") {
      return h.div.class("app-page home").children(Skeleton(h, { lines: 8 }))
    }
    return h.lazy(
      view,
      props,
      model,
      rating,
      info?.label ?? rating,
      catalog,
      featuredHomeMetrics(catalog)
    )
  }
})
