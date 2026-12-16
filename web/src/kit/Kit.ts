// The showcase (`/kit`): each component in its states, with SoloQ data, then a composed example.
import { UiSchema } from "@effect/ui"
import { Html, HtmlSubscription } from "@effect/ui/html"
import { Schema } from "effect"
import { fold, num, t } from "../i18n/index.ts"
import {
  Badge,
  barsSvg,
  Button,
  ChampionIcon,
  ChampionMark,
  Checkbox,
  Chip,
  type CommandItem,
  CommandPalette,
  CompareRows,
  ComparisonHeader,
  ContextFooter,
  DataTable,
  Delta,
  Dialog,
  Distribution,
  DotMark,
  EditableChip,
  EmptyState,
  ErrorState,
  ExportPngButton,
  FilterBar,
  Grid,
  Histogram,
  Icon,
  IconButton,
  ICONS,
  IconTip,
  Input,
  Kbd,
  KDA,
  LinkButton,
  ListRows,
  MetricGrid,
  noHover,
  Panel,
  PCT_STEPS,
  pctTone,
  PercentileBar,
  PercentileBars,
  PercentileCell,
  PercentileLegend,
  PizzaChart,
  pizzaSvg,
  PlayerCell,
  PlayerHeader,
  Popover,
  RadarChart,
  radarSvg,
  RankBadge,
  RatingBreakdown,
  RoleIcon,
  ROLES,
  Row,
  SearchInput,
  Section,
  Segmented,
  Select,
  type SelectItem,
  ShareCard,
  Sidebar,
  Skeleton,
  Sparkline,
  Split,
  Stack,
  Stat,
  StatTile,
  StatTiles,
  Stepper,
  StickyBar,
  SwarmChart,
  swarmSvg,
  Tabs,
  Text,
  TierToggle,
  Toasts,
  Toggle,
  Tooltip,
  Topbar,
  WatchStar,
  WinLoss,
  WinLossStrip
} from "../ui/index.ts"
import { cardPlayer, csSwarm, damageSwarm, midReference, profile, RADAR6, RADAR8, subset } from "./charts.ts"
import { scoutingColumns } from "./columns.ts"
import { makePlayers, type Player, POOLS, referenceValues } from "./data.ts"
import { chartsTwoD } from "./PlaneCharts.ts"
import "./Kit.css"

const Msg = UiSchema.TaggedEnum({
  Picked: { key: Schema.String, value: Schema.String },
  Toggled: { key: Schema.String },
  Typed: { key: Schema.String, value: Schema.String },
  AddedFilter: { value: Schema.String },
  RemovedFilter: { key: Schema.String },
  ClearedFilters: {},
  OpenedDialog: {},
  ClosedDialog: {},
  OpenedDrawer: {},
  ClosedDrawer: {},
  OpenedPalette: {},
  ClosedPalette: {},
  PickedCommand: { id: Schema.String },
  PushedToast: { tone: Schema.String },
  ClosedToast: { key: Schema.String },
  OpenedPlayer: { id: Schema.String },
  Retried: {},
  Ignored: {}
})
const M = Msg

const PLAYERS = makePlayers(2000)
const REFERENCE = referenceValues(67)
const MIDS = midReference(PLAYERS, 150)
const CS_SWARM = csSwarm(MIDS.slice(0, 67))
const DMG_SWARM = damageSwarm(MIDS)

const COMMANDS: ReadonlyArray<CommandItem> = [
  { id: "go:players", group: t("kit.nav.screens"), label: t("kit.nav.players"), icon: "users" },
  { id: "go:compare", group: t("kit.nav.screens"), label: t("kit.button.compare"), icon: "compare" },
  { id: "go:follows", group: t("kit.nav.screens"), label: t("kit.nav.follows"), icon: "star" },
  { id: "go:metrics", group: t("kit.nav.screens"), label: t("kit.nav.metrics"), icon: "chart" },
  { id: "go:settings", group: t("kit.nav.screens"), label: t("kit.tip.settings"), icon: "settings" },
  ...PLAYERS.slice(0, 150).map((p): CommandItem => ({
    id: `player:${p.id}`,
    group: t("kit.nav.players"),
    label: `${p.name}#${p.tag}`,
    sub: `${ROLES.find((r) => r.role === p.role)!.label}`,
    icon: "user"
  }))
]

const FILTER_ITEMS: ReadonlyArray<SelectItem> = [
  ...ROLES.map((r) => ({ value: `role=${r.role}`, label: t("kit.filter.roleItem", { role: r.label }) })),
  { value: "rank=ELITE", label: t("kit.filter.rankElite") },
  { value: "rank=GM", label: t("kit.filter.rankGm") },
  { value: "wr=55", label: t("kit.filter.wrItem") },
  { value: "games=100", label: t("kit.filter.gamesItem") }
]

const filterChip = (f: string) => {
  const [k, v = ""] = f.split("=")
  if (k === "role") return { name: t("kit.field.role"), value: ROLES.find((r) => r.role === v)?.label ?? v }
  if (k === "rank") {
    return { name: t("kit.field.rank"), value: v === "ELITE" ? t("kit.filter.valElite") : t("kit.filter.valGm") }
  }
  if (k === "wr") return { name: t("kit.filter.nameWr"), value: t("kit.filter.valWr", { v }) }
  return { name: t("kit.filter.nameGames"), value: t("kit.filter.valGames", { v }) }
}

const filterCache = new Map<string, ReadonlyArray<Player>>()
/** The filtered rows, memoized: the same filter returns the same array (the table sort benefits). */
const filtered = (filters: ReadonlyArray<string>, query: string): ReadonlyArray<Player> => {
  const key = `${filters.join("|")}#${query.trim()}`
  const hit = filterCache.get(key)
  if (hit !== undefined) return hit
  const q = fold(query.trim())
  const rows = PLAYERS.filter((p) =>
    filters.every((f) => {
      const [k, v = ""] = f.split("=")
      return k === "role" ?
        p.role === v
        : k === "rank" ?
        (v === "ELITE"
          ? ["CHALLENGER", "GRANDMASTER", "MASTER"].includes(p.tier)
          : ["CHALLENGER", "GRANDMASTER"].includes(p.tier))
        : k === "wr" ?
        p.winrate >= Number(v)
        : p.games >= Number(v)
    }) && (q === "" || fold(`${p.name}#${p.tag}`).includes(q))
  )
  if (filterCache.size > 30) filterCache.clear()
  filterCache.set(key, rows)
  return rows
}

/** One filter per family ("role", "rank"...): adding one replaces the previous one. */
const addFilter = (
  filters: ReadonlyArray<string>,
  value: string
) => [...filters.filter((f) => f.split("=")[0] !== value.split("=")[0]), value]

const SWATCHES: ReadonlyArray<{ readonly name: string; readonly value: string }> = [
  { name: "bg", value: "var(--bg)" },
  { name: "surface-1", value: "var(--surface-1)" },
  { name: "surface-2", value: "var(--surface-2)" },
  { name: "line", value: "var(--line)" },
  { name: "line-strong", value: "var(--line-strong)" },
  { name: "ink", value: "var(--ink)" },
  { name: "ink-2", value: "var(--ink-2)" },
  { name: "ink-3", value: "var(--ink-3)" },
  ...PCT_STEPS.map((s) => ({ name: `pct-${s.tone}`, value: `var(--pct-${s.tone})` }))
]

export const Kit = Html.component({
  name: "Kit",
  model: Schema.Struct({
    s: Schema.Struct({
      seg: Schema.String,
      seg2: Schema.String,
      tab: Schema.String,
      select: Schema.String,
      search: Schema.String,
      name: Schema.String,
      q2: Schema.String,
      lp: Schema.String,
      reason: Schema.String,
      tableMode: Schema.String,
      composedTab: Schema.String
    }),
    b: Schema.Record(Schema.String, Schema.Boolean),
    filters: Schema.Array(Schema.String),
    toasts: Schema.Array(Schema.Struct({ key: Schema.String, text: Schema.String, tone: Schema.String })),
    toastSeq: Schema.Number,
    opened: Schema.String
  }),
  message: Msg
}).make({
  init: () => ({
    s: {
      seg: "30",
      seg2: "all",
      tab: "overview",
      select: "mid",
      search: "",
      name: "SilentFox",
      q2: "",
      lp: "500",
      reason: "",
      tableMode: "data",
      composedTab: "players"
    },
    b: { check: true, check2: false, toggle: true, toggle2: false, palette: false, dialog: false },
    filters: ["role=MID"],
    toasts: [],
    toastSeq: 0,
    opened: ""
  }),
  update: {
    Picked: ($, { key, value }) => $.evolve({ s: (s) => ({ ...s, [key]: value }) }),
    Typed: ($, { key, value }) => $.evolve({ s: (s) => ({ ...s, [key]: value }) }),
    Toggled: ($, { key }) => $.evolve({ b: (b) => ({ ...b, [key]: b[key] !== true }) }),
    AddedFilter: ($, { value }) => $.evolve({ filters: (f) => addFilter(f, value) }),
    RemovedFilter: ($, { key }) => $.evolve({ filters: (f) => f.filter((x) => x !== key) }),
    ClearedFilters: ($) => $.evolve({ filters: [] }),
    OpenedDialog: ($) => $.evolve({ b: (b) => ({ ...b, dialog: true }) }),
    ClosedDialog: ($) => $.evolve({ b: (b) => ({ ...b, dialog: false }) }),
    OpenedDrawer: ($) => $.evolve({ b: (b) => ({ ...b, drawer: true }) }),
    ClosedDrawer: ($) => $.evolve({ b: (b) => ({ ...b, drawer: false }) }),
    OpenedPalette: ($) => $.evolve({ b: (b) => ({ ...b, palette: true }) }),
    ClosedPalette: ($) => $.evolve({ b: (b) => ({ ...b, palette: false }) }),
    PickedCommand: ($, { id }) => $.evolve({ b: (b) => ({ ...b, palette: false }), opened: id }),
    PushedToast: ($, { tone }) =>
      $.evolve({
        toasts: (list) => [...list.slice(-2), {
          key: `t${$.model.toastSeq}`,
          tone,
          text: tone === "ok"
            ? t("kit.toast.ok")
            : tone === "error"
            ? t("kit.toast.error")
            : t("kit.toast.info")
        }],
        toastSeq: (n) => n + 1
      }),
    ClosedToast: ($, { key }) => $.evolve({ toasts: (list) => list.filter((x) => x.key !== key) }),
    OpenedPlayer: ($, { id }) => $.evolve({ opened: id }),
    Retried: ($) => $.evolve({ s: (s) => ({ ...s, tableMode: "data" }) }),
    Ignored: ($) => $.model
  },
  subscriptions: () => [
    HtmlSubscription.onDocument(
      "keydown",
      ({ ctrl, key, meta }) => ((ctrl || meta) && key.toLowerCase() === "k" ? M.OpenedPalette() : undefined),
      { preventDefault: true }
    )
  ],
  view: (h, model) => {
    const s = model.s
    const b = model.b
    const pick = (key: string) => (value: string) => M.Picked({ key, value })
    const toggle = (key: string) => M.Toggled({ key })
    const rows = s.tableMode === "empty" ? [] : PLAYERS
    const composed = filtered(model.filters, s.q2 ?? "")
    const me = PLAYERS[3]!
    const full = PLAYERS.filter((p) => p.pct.every((v) => v !== null))
    const a = full.find((p) => (p.pct[0] ?? 0) > 70 && p.role === "MID") ?? full[0]!
    const c = full.find((p) => p !== a && p.role === "MID" && (p.pct[4] ?? 0) > 60) ?? full[1]!
    const P_A = profile(a)
    const P_C = profile(c)

    return h.div.class("kit").children(
      h.div.class("kit-wrap").children(
        h.header.class("kit-head").children(
          h.div.children(
            h.h1.children(t("kit.title")),
            h.p.children(
              t("kit.subtitle")
            )
          ),
          Button(h, { label: t("kit.search"), icon: "search", kbd: "⌘K" }).on("click", M.OpenedPalette())
        ),
        Section(h, {
          id: "base",
          title: t("kit.section.base.title"),
          text: t("kit.section.base.text"),
          children: [
            Row(h, { gap: "sm", align: "start" }).children(
              SWATCHES.map((x) =>
                h.div.key(x.name).class("kit-swatch").children(h.i.style({ "--sw": x.value }), h.b.children(x.name))
              )
            ),
            h.div.class("kit-type").children(
              Text(h, { size: "xl", strong: true }).children(t("kit.base.title20")),
              h.span.children(t("kit.base.body")),
              Text(h, { tone: "muted" }).children(t("kit.base.muted")),
              Text(h, { tone: "faint" }).children(t("kit.base.faint")),
              Text(h, { mono: true }).children(t("kit.base.mono"))
            ),
            h.div.class("kit-icons").children(
              ICONS.map((n) => h.div.key(n).class("kit-icon").children(Icon(h, n, { size: 18 }), n))
            )
          ]
        }),
        Section(h, {
          id: "buttons",
          title: t("kit.section.buttons.title"),
          text: t("kit.section.buttons.text"),
          children: [
            Row(h).children(
              Button(h, { variant: "primary", label: t("kit.button.compare"), kbd: "C" }),
              Button(h, { label: t("kit.button.secondary") }),
              Button(h, { variant: "ghost", label: t("kit.button.ghost") }),
              Button(h, { variant: "primary", icon: "plus", label: t("kit.button.add") }),
              Button(h, { icon: "refresh", label: t("kit.button.refresh") }),
              LinkButton(h, "https://op.gg", { icon: "external", label: t("kit.button.external"), external: true }),
              Kbd(h, "⌘K"),
              Kbd(h, "↑"),
              Kbd(h, "↓"),
              Kbd(h, "↵")
            ),
            Row(h).children(
              Button(h, { variant: "primary", size: "sm", label: t("kit.button.small") }),
              Button(h, { size: "sm", label: t("kit.button.smallSecondary") }),
              Button(h, { variant: "ghost", size: "sm", label: t("kit.button.smallGhost") }),
              Button(h, { variant: "primary", label: t("kit.button.collect"), pending: true }),
              Button(h, { label: t("kit.button.running"), pending: true }),
              Button(h, { variant: "primary", label: t("kit.disabled"), disabled: true }),
              Button(h, { label: t("kit.disabled"), disabled: true }),
              Button(h, { variant: "ghost", label: t("kit.disabled"), disabled: true })
            ),
            Row(h, { gap: "sm" }).children(
              IconTip(h, { key: "tip-star", icon: "star", label: t("kit.tip.follow"), shortcut: "S" }),
              IconTip(h, { key: "tip-cmp", icon: "compare", label: t("kit.button.compare"), shortcut: "C" }),
              IconTip(h, { key: "tip-filter", icon: "filter", label: t("kit.tip.filter"), pressed: b.toggle }),
              IconTip(h, { key: "tip-set", icon: "settings", label: t("kit.tip.settings") }),
              IconTip(h, { key: "tip-off", icon: "trash", label: t("kit.tip.delete"), disabled: true }),
              IconButton(h, "refresh", t("kit.button.refresh"), { size: "sm" }),
              IconButton(h, "more", t("kit.tip.moreActions"), { pending: true }),
              WatchStar(h, { on: true, label: t("kit.tip.follow") }),
              WatchStar(h, { on: false, label: t("kit.tip.follow") }),
              Delta(h, 12),
              Delta(h, -3),
              Delta(h, 0)
            )
          ]
        }),
        Section(h, {
          id: "fields",
          title: t("kit.section.fields.title"),
          text: t("kit.section.fields.text"),
          children: [
            Grid(h, { cols: 3 }).children(
              Stack(h).children(
                Input(h, {
                  label: t("kit.field.riotId"),
                  placeholder: t("kit.field.summoner"),
                  value: s.name ?? "",
                  onInput: (value) => M.Typed({ key: "name", value })
                }),
                Input(h, {
                  label: t("kit.disabled"),
                  value: t("kit.disabled"),
                  disabled: true,
                  onInput: () => M.Ignored()
                }),
                Input(h, { label: t("kit.field.invalid"), value: "x", invalid: true, onInput: () => M.Ignored() }),
                Input(h, {
                  label: t("kit.field.number"),
                  value: "150",
                  mono: true,
                  size: "sm",
                  onInput: () => M.Ignored()
                })
              ),
              Stack(h).children(
                SearchInput(h, {
                  label: t("kit.field.searchPlayer"),
                  placeholder: t("kit.field.searchPlayer"),
                  hint: "⌘K",
                  value: s.search ?? "",
                  onInput: (value) => M.Typed({ key: "search", value }),
                  onClear: M.Typed({ key: "search", value: "" })
                }),
                Row(h, { gap: "sm" }).children(
                  Select(h, {
                    key: "sel-role",
                    label: t("kit.field.role"),
                    value: s.select ?? "mid",
                    items: [
                      { value: "top", label: t("kit.role.top") },
                      { value: "jungle", label: t("kit.role.jungle") },
                      { value: "mid", label: t("kit.role.mid") },
                      { value: "bot", label: t("kit.role.bot") },
                      { value: "support", label: t("kit.role.support"), hint: "S" },
                      { value: "x", label: t("kit.field.unavailable"), disabled: true }
                    ],
                    onPick: pick("select")
                  }),
                  Select(h, {
                    key: "sel-actions",
                    label: t("kit.field.actions"),
                    trigger: t("kit.field.actions"),
                    items: [{ value: "csv", label: t("kit.field.exportCsv") }, {
                      value: "copy",
                      label: t("kit.field.copyLink")
                    }],
                    onPick: () => M.PushedToast({ tone: "info" })
                  }),
                  Select(h, {
                    key: "sel-off",
                    label: t("kit.disabled"),
                    trigger: t("kit.disabled"),
                    disabled: true,
                    items: [],
                    onPick: () => M.Ignored()
                  })
                ),
                Segmented(h, {
                  label: t("kit.field.period"),
                  value: s.seg ?? "30",
                  options: [{ value: "14", label: t("kit.period.14") }, { value: "30", label: t("kit.period.30") }, {
                    value: "60",
                    label: t("kit.period.60")
                  }],
                  onPick: pick("seg")
                }),
                Segmented(h, {
                  label: t("kit.field.rank"),
                  size: "sm",
                  value: s.seg2,
                  options: [
                    { value: "all", label: t("kit.rank.all") },
                    { value: "elite", label: t("kit.rank.elite") },
                    {
                      value: "chall",
                      label: t("kit.rank.challenger")
                    },
                    { value: "x", label: t("kit.field.other"), disabled: true }
                  ],
                  onPick: pick("seg2")
                })
              ),
              Stack(h).children(
                Checkbox(h, { checked: b.check === true, label: t("kit.field.followedOnly") }).on(
                  "click",
                  toggle("check")
                ),
                Checkbox(h, { checked: b.check2 === true, label: t("kit.field.hideLowSample") }).on(
                  "click",
                  toggle("check2")
                ),
                Checkbox(h, { checked: false, mixed: true, label: t("kit.field.partial") }),
                Checkbox(h, { checked: true, label: t("kit.field.disabledF"), disabled: true }),
                Toggle(h, { on: b.toggle === true, label: t("kit.field.autoRefresh") }).on("click", toggle("toggle")),
                Toggle(h, { on: b.toggle2 === true, label: t("kit.field.rankAlerts") }).on("click", toggle("toggle2")),
                Toggle(h, { on: false, label: t("kit.disabled"), disabled: true })
              )
            )
          ]
        }),
        Section(h, {
          id: "filters",
          title: t("kit.section.filters.title"),
          text: t("kit.section.filters.text"),
          children: [
            FilterBar(h, {
              sticky: false,
              chips: model.filters.map((f) => ({ key: f, ...filterChip(f), onRemove: M.RemovedFilter({ key: f }) })),
              available: FILTER_ITEMS,
              onAdd: (value) => M.AddedFilter({ value }),
              onClear: M.ClearedFilters()
            }),
            Row(h).children(
              Chip(h, { key: "c1", name: t("kit.chip.region"), value: "EUW" }),
              Chip(h, { key: "c2", name: t("kit.chip.queue"), value: "SoloQ", onRemove: M.Ignored() }),
              EditableChip(h, {
                key: "c3",
                name: t("kit.chip.lp"),
                value: s.lp === "" ? "–" : t("kit.chip.lpValue", { lp: s.lp }),
                onRemove: M.Ignored(),
                edit: [
                  Stepper(h, {
                    label: t("kit.chip.lpMin"),
                    showLabel: true,
                    value: s.lp,
                    step: 100,
                    start: 500,
                    min: 0,
                    onChange: (value) => M.Typed({ key: "lp", value })
                  }),
                  Row(h, { gap: "sm" }).children(
                    ([
                      ["CHALLENGER", t("scouting.tier.CHALLENGER")],
                      ["GRANDMASTER", t("scouting.tier.GRANDMASTER")],
                      ["MASTER", t("scouting.tier.MASTER")],
                      ["DIAMOND", t("scouting.tier.DIAMOND")]
                    ] as const).map(([tier, label]) =>
                      TierToggle(h, { tier, label, pressed: b[`tier-${tier}`] === true }).on(
                        "click",
                        M.Toggled({ key: `tier-${tier}` })
                      )
                    )
                  )
                ]
              }),
              Badge(h, t("kit.badge.followed")),
              Badge(h, t("kit.badge.new"), { outline: true }),
              Badge(h, "67")
            )
          ]
        }),
        Section(h, {
          id: "percentiles",
          title: t("kit.section.pct.title"),
          text: t("kit.section.pct.text"),
          children: [
            PercentileLegend(h),
            Row(h, { gap: "lg", align: "start" }).children(
              Stack(h, { gap: "sm" }).children(
                [4, 17, 20, 39, 40, 59, 60, 79, 80, 97].map((v) =>
                  h.div.key(String(v)).class("kit-w140").children(PercentileCell(h, v))
                ),
                h.div.class("kit-w140").children(PercentileCell(h, null)),
                h.div.class("kit-w140").children(PercentileCell(h, 72, true))
              ),
              h.div.class("kit-w360").children(
                Stack(h).children(
                  PercentileBar(h, { label: t("kit.pct.cs10"), value: 91, detail: t("kit.pct.cs10Detail") }),
                  PercentileBar(h, { label: t("kit.pct.goldDiff"), value: 68 }),
                  PercentileBar(h, { label: t("kit.pct.killPart"), value: 47 }),
                  PercentileBar(h, { label: t("kit.pct.deaths"), value: 26 }),
                  PercentileBar(h, { label: t("kit.pct.vision"), value: 8, detail: num(11.2, 1) }),
                  PercentileBar(h, { label: t("kit.pct.firstBlood"), value: null, detail: t("kit.pct.notEnough") }),
                  PercentileBar(h, {
                    label: t("kit.pct.pool"),
                    value: 72,
                    detail: t("kit.pct.poolDetail"),
                    neutral: true
                  })
                )
              ),
              Stack(h, { gap: "sm" }).children(
                Text(h, { tone: "faint" }).children(`pctTone(79) = ${pctTone(79)}, pctTone(80) = ${pctTone(80)}`)
              )
            )
          ]
        }),
        Section(h, {
          id: "radar",
          title: t("kit.section.radar.title"),
          text: t("kit.section.radar.text"),
          children: [
            Row(h, { gap: "lg", align: "start" }).children(
              h.div.class("kit-w420").children(
                RadarChart(h, {
                  key: "radar-1",
                  series: [subset(P_A, RADAR8)],
                  caption: t("kit.caption.vsMid")
                })
              ),
              h.div.class("kit-w420").children(
                RadarChart(h, {
                  key: "radar-2",
                  series: [subset(P_A, RADAR8), subset(P_C, RADAR8)],
                  caption: t("kit.caption.vsMid")
                })
              ),
              h.div.class("kit-w300").children(
                RadarChart(h, { key: "radar-3", series: [subset(P_A, RADAR8.slice(0, 5))] })
              )
            ),
            Row(h, { gap: "lg", align: "start" }).children(
              h.div.class("kit-w420").children(
                RadarChart(h, {
                  key: "radar-4",
                  mode: "raw",
                  series: [subset(P_A, RADAR6)],
                  caption: t("kit.caption.perGame")
                })
              ),
              h.div.class("kit-w420").children(
                RadarChart(h, {
                  key: "radar-5",
                  mode: "raw",
                  series: [subset(P_A, RADAR6), subset(P_C, RADAR6)],
                  caption: t("kit.caption.perGameScale")
                })
              )
            )
          ]
        }),
        Section(h, {
          id: "swarm",
          title: t("kit.section.swarm.title"),
          text: t("kit.section.swarm.text"),
          children: [
            SwarmChart(h, { key: "swarm-cs", options: CS_SWARM, caption: t("kit.caption.swarmCs") }),
            SwarmChart(h, {
              key: "swarm-dmg",
              options: DMG_SWARM,
              caption: t("kit.caption.swarmDmg")
            }),
            SwarmChart(h, {
              key: "swarm-dot",
              options: { ...CS_SWARM, mark: DotMark },
              caption: t("kit.caption.dotMark")
            }),
            SwarmChart(h, {
              key: "swarm-champ",
              options: { ...DMG_SWARM, mark: ChampionMark((p) => p.data as { id: number; name: string } | undefined) },
              caption: t("kit.caption.champMark")
            })
          ]
        }),
        Section(h, {
          id: "pizza",
          title: t("kit.section.pizza.title"),
          text: t("kit.section.pizza.text"),
          children: [
            h.div.class("kit-center").children(
              h.div.class("kit-w700").children(
                PizzaChart(h, {
                  key: "pizza",
                  series: P_A,
                  id: "pz",
                  caption: t("kit.caption.pizza")
                })
              )
            )
          ]
        }),
        Section(h, {
          id: "bars",
          title: t("kit.section.bars.title"),
          text: t("kit.section.bars.text"),
          children: [
            Row(h, { gap: "lg", align: "start" }).children(
              h.div.class("kit-w560").children(
                PercentileBars(h, { key: "bars", series: P_A, caption: t("kit.caption.sorted") })
              ),
              h.div.class("kit-w560").children(
                Histogram(h, {
                  key: "hist",
                  values: MIDS.map((p, i) => 66 + (p.pct[0] ?? 0) * 0.27 + (((i * 37 + 11) % 11) - 5) * 0.15),
                  title: t("kit.pct.cs10"),
                  me: { value: 84.2, label: P_A.player },
                  unit: t("kit.unit.cs"),
                  caption: t("kit.caption.hist")
                })
              )
            )
          ]
        }),
        Section(h, {
          id: "cards",
          title: t("kit.section.cards.title"),
          text: t("kit.section.cards.text"),
          children: [
            Row(h, { gap: "lg", align: "start" }).children(
              Stack(h).children(
                h.div.class("kit-card").children(ShareCard(h, {
                  id: "card-square",
                  format: "square",
                  label: t("kit.card.pizza"),
                  header: PlayerHeader(cardPlayer(a), { crest: 88 }),
                  footer: ContextFooter(t("kit.card.footerMid")),
                  body: (box) => pizzaSvg(h, { series: P_A, id: "pzc" }, noHover, box)
                })),
                ExportPngButton(h, {
                  key: "exp-square",
                  props: { target: "card-square", filename: t("kit.card.fileSquare") }
                })
              ),
              Stack(h).children(
                h.div.class("kit-card").children(ShareCard(h, {
                  id: "card-portrait",
                  format: "portrait",
                  label: t("kit.card.radar"),
                  header: ComparisonHeader([cardPlayer(a), cardPlayer(c)]),
                  footer: ContextFooter(t("kit.card.footerMid")),
                  body: (box) => radarSvg(h, { series: [subset(P_A, RADAR8), subset(P_C, RADAR8)] }, noHover, box)
                })),
                ExportPngButton(h, {
                  key: "exp-portrait",
                  props: { target: "card-portrait", filename: t("kit.card.filePortrait") }
                })
              ),
              Stack(h).children(
                h.div.class("kit-card").children(ShareCard(h, {
                  id: "card-swarm",
                  format: "square",
                  label: t("kit.card.swarm"),
                  header: PlayerHeader(cardPlayer(c)),
                  footer: ContextFooter(t("kit.card.footerDmg")),
                  body: (box) => swarmSvg(h, DMG_SWARM, noHover, box)
                })),
                ExportPngButton(h, {
                  key: "exp-swarm",
                  props: { target: "card-swarm", filename: t("kit.card.fileSwarm") }
                })
              ),
              Stack(h).children(
                h.div.class("kit-card").children(ShareCard(h, {
                  id: "card-bars",
                  format: "square",
                  label: t("kit.card.bars"),
                  header: PlayerHeader(cardPlayer(a)),
                  footer: ContextFooter(t("kit.card.footerMid")),
                  body: (box) => barsSvg(h, P_A, noHover, box)
                })),
                ExportPngButton(h, {
                  key: "exp-bars",
                  props: { target: "card-bars", filename: t("kit.card.fileBars") }
                })
              )
            )
          ]
        }),
        chartsTwoD(h, { a, c, players: PLAYERS, mids: MIDS }),
        Section(h, {
          id: "lol",
          title: t("kit.section.lol.title"),
          text: t("kit.section.lol.text"),
          children: [
            Row(h, { gap: "lg" }).children(
              ROLES.map((r) => h.span.key(r.role).children(RoleIcon(h, r.role, { size: 20, showLabel: true })))
            ),
            Row(h, { gap: "sm" }).children(
              Object.values(POOLS).flatMap((p) => p.slice(0, 4)).map((c) =>
                h.span.key(String(c.id)).children(ChampionIcon(h, { ...c, size: 28 }))
              )
            ),
            Row(h, { gap: "lg" }).children(
              RankBadge(h, { tier: "CHALLENGER", lp: 1042 }),
              RankBadge(h, { tier: "GRANDMASTER", lp: 512 }),
              RankBadge(h, { tier: "MASTER", lp: 88 }),
              RankBadge(h, { tier: "DIAMOND", division: 1, lp: 74 }),
              RankBadge(h, { tier: "EMERALD", division: 2, lp: 33 }),
              RankBadge(h, { tier: "GOLD", division: 3, lp: 12, size: 56 }),
              RankBadge(h, { tier: "CHALLENGER", lp: 900, size: 40, label: false }),
              RankBadge(h, { tier: "PLATINUM", division: 4, lp: 0 })
            ),
            Row(h, { gap: "lg" }).children(
              PlayerCell(h, { name: "SilentFox", tag: "EUW", role: "MID" }),
              PlayerCell(h, { name: "HollowWarden", tag: "1337", role: "JUNGLE" }),
              PlayerCell(h, { name: "NeonLynx", tag: "LFT", role: "SUPPORT" }),
              WinLoss(h, true),
              WinLoss(h, false),
              WinLossStrip(h, [true, true, false, true, false]),
              KDA(h, { k: 8, d: 2, a: 11 }),
              KDA(h, { k: 2, d: 7, a: 3 }),
              KDA(h, { k: 6, d: 0, a: 4 })
            )
          ]
        }),
        Section(h, {
          id: "table",
          title: t("kit.section.table.title"),
          text: t("kit.section.table.text"),
          children: [
            Row(h, { gap: "sm" }).children(
              Segmented(h, {
                label: t("kit.table.state"),
                size: "sm",
                value: s.tableMode ?? "data",
                options: [{ value: "data", label: t("kit.table.data") }, {
                  value: "loading",
                  label: t("kit.table.loading")
                }, {
                  value: "empty",
                  label: t("kit.table.empty")
                }, { value: "error", label: t("kit.table.error") }],
                onPick: pick("tableMode")
              }),
              Text(h, { tone: "faint" }).children(
                model.opened === "" ? t("kit.table.hint") : t("kit.table.opened", { id: model.opened })
              )
            ),
            h.div.class("kit-table").children(
              s.tableMode === "error"
                ? ErrorState(h, { message: t("kit.table.serverTimeout"), onRetry: M.Retried() })
                : DataTable(h, {
                  key: "scouting",
                  label: t("kit.table.label"),
                  columns: scoutingColumns,
                  rows,
                  loading: s.tableMode === "loading",
                  initialSort: { key: "rank", desc: true },
                  onOpen: (id) => M.OpenedPlayer({ id }),
                  emptyTitle: t("kit.table.noPlayer"),
                  emptyText: t("kit.table.noMatch")
                })
            )
          ]
        }),
        Section(h, {
          id: "numbers",
          title: t("kit.section.numbers.title"),
          text: t("kit.section.numbers.text"),
          children: [
            Grid(h, { cols: 4 }).children(
              Panel(h, {
                children: [
                  Stat(h, {
                    label: t("kit.stat.games"),
                    value: num(48213),
                    delta: 1204,
                    deltaLabel: t("kit.stat.thisWeek")
                  })
                ]
              }),
              Panel(h, {
                children: [
                  Stat(h, {
                    label: t("kit.filter.nameWr"),
                    value: num(54.3, 1),
                    unit: t("kit.unit.percent").trim(),
                    delta: -1.2,
                    deltaLabel: t("kit.stat.over30"),
                    spark: me.trend
                  })
                ]
              }),
              Panel(h, {
                children: [
                  Stat(h, { label: t("kit.pct.cs10"), value: num(82.4, 1), spark: [70, 72, 71, 75, 78, 77, 80, 82] })
                ]
              }),
              Panel(h, { children: [Stat(h, { label: t("kit.stat.followed"), value: "67" })] })
            ),
            Row(h, { gap: "lg", align: "start" }).children(
              h.div.class("kit-w420").children(
                Distribution(h, {
                  label: t("kit.pct.cs10"),
                  reference: REFERENCE,
                  value: 33.5,
                  unit: t("kit.unit.cs").trim()
                })
              ),
              h.div.class("kit-w420").children(
                Distribution(h, { label: t("kit.stat.deathsPerGame"), reference: REFERENCE, value: 11.2 })
              ),
              Row(h).children(
                Sparkline(h, { values: me.trend, label: t("kit.stat.trend"), width: 96, height: 28 }),
                Sparkline(h, { values: [5, 4, 4, 3, 2, 3, 1], label: t("kit.stat.drop") })
              )
            )
          ]
        }),
        Section(h, {
          id: "layout",
          title: t("kit.section.layout.title"),
          text: t("kit.section.layout.text"),
          children: [
            StickyBar(h, { label: t("player.filters") }).children(
              Segmented(h, {
                label: t("scouting.period"),
                size: "sm",
                value: s.tableMode ?? "data",
                options: [{ value: "data", label: t("scouting.period.n", { n: 7 }) }, {
                  value: "loading",
                  label: t("scouting.period.n", { n: 30 })
                }],
                onPick: pick("tableMode")
              })
            ),
            StatTiles(h).children(
              StatTile(h, { label: t("player.stat.rank"), value: "Master", note: t("rank.lp", { lp: num(214) }) }),
              StatTile(h, { label: t("player.stat.games"), value: num(123), note: t("scouting.period.n", { n: 30 }) }),
              StatTile(h, { label: t("player.stat.winrate"), value: `${num(52.8, 1)}%` }),
              StatTile(h, {
                label: t("player.col.rating"),
                value: "71",
                pct: 71,
                note: t("player.stat.ratingNote", { games: 123 }),
                pop: [RatingBreakdown(h, {
                  title: t("player.col.rating"),
                  rows: P_A.values.slice(0, 5).map((m, i) => ({
                    key: m.metric,
                    label: m.label,
                    share: [0.3, 0.25, 0.2, 0.15, 0.1][i] ?? 0.1,
                    pct: m.pct ?? null
                  }))
                })]
              })
            ),
            Split(h, { weight: "left" }).children(
              Panel(h, {
                title: t("kit.layout.left"),
                children: [Text(h, { tone: "faint" }).children(t("kit.layout.left"))]
              }),
              Panel(h, {
                title: t("kit.layout.right"),
                children: [1, 2, 3, 4, 5, 6].map((n) =>
                  PercentileBar(h, { label: `${n}`, value: n * 15 }).key(String(n))
                )
              })
            ),
            MetricGrid(h, {
              label: t("player.allMetrics"),
              columns: { value: t("player.col.value"), pct: t("player.col.percentile"), games: t("player.col.games") },
              groups: [{
                key: "lane",
                label: t("kit.cat.lane"),
                rows: [
                  {
                    key: "a",
                    label: "CSM@10",
                    title: t("kit.pct.cs10"),
                    value: "7,4 CS/min",
                    pct: 82,
                    games: "48",
                    spread: "±0,6"
                  },
                  { key: "b", label: "GD@15", title: t("kit.pct.cs10"), value: "312", pct: 31, games: "48" },
                  { key: "c", label: "POOL", title: t("kit.pct.cs10"), value: "9", pct: 55, neutral: true, games: "48" }
                ]
              }, {
                key: "combat",
                label: t("kit.cat.combat"),
                rows: [{ key: "d", label: "KP", title: t("kit.pct.cs10"), value: "61%", pct: 12, games: "48" }]
              }]
            })
          ]
        }),
        Section(h, {
          id: "navigation",
          title: t("kit.section.nav.title"),
          text: t("kit.section.nav.text"),
          children: [
            Tabs(h, {
              key: "tabs",
              value: s.tab ?? "overview",
              tabs: [{ value: "overview", label: t("kit.tab.overview") }, {
                value: "games",
                label: t("kit.filter.nameGames"),
                count: 214
              }, {
                value: "champs",
                label: t("kit.tab.champions"),
                count: 18
              }, { value: "off", label: t("kit.disabled"), disabled: true }],
              onPick: pick("tab")
            }),
            Topbar(h, {
              crumbs: [{ label: t("kit.nav.players"), href: "#" }, { label: t("kit.role.mid"), href: "#" }, {
                label: "SilentFox#EUW"
              }],
              actions: [
                IconTip(h, { key: "tb-star", icon: "star", label: t("kit.nav.follow"), shortcut: "S" }),
                Button(h, { variant: "primary", size: "sm", label: t("kit.button.compare") })
              ]
            })
          ]
        }),
        Section(h, {
          id: "overlays",
          title: t("kit.section.overlays.title"),
          text: t("kit.section.overlays.text"),
          children: [
            Row(h).children(
              Tooltip(h, { key: "tt-name", label: t("kit.overlay.tooltip"), children: ["SilentFox#EUW"] }),
              Popover(h, {
                key: "pop",
                label: t("kit.overlay.columns"),
                trigger: t("kit.overlay.columns"),
                children: [
                  Text(h, { tone: "faint" }).children(t("kit.overlay.shownColumns")),
                  Checkbox(h, { checked: true, label: t("kit.overlay.earlyGame") }),
                  Checkbox(h, { checked: true, label: t("kit.overlay.combat") }),
                  Checkbox(h, { checked: false, label: t("kit.overlay.results") })
                ]
              }),
              Button(h, { label: t("kit.overlay.openDialog") }).on("click", M.OpenedDialog()),
              Button(h, { label: t("kit.overlay.toastInfo") }).on("click", M.PushedToast({ tone: "info" })),
              Button(h, { label: t("kit.overlay.toastOk") }).on("click", M.PushedToast({ tone: "ok" })),
              Button(h, { label: t("kit.overlay.toastError") }).on("click", M.PushedToast({ tone: "error" }))
            )
          ]
        }),
        Section(h, {
          id: "states",
          title: t("kit.section.states.title"),
          text: t("kit.section.states.text"),
          children: [
            Grid(h, { cols: 3 }).children(
              Panel(h, {
                title: t("kit.table.empty"),
                children: [
                  EmptyState(h, {
                    icon: "star",
                    title: t("kit.state.noFollowed"),
                    text: t("kit.state.noFollowedText"),
                    action: { label: t("kit.state.seePlayers"), onClick: M.Ignored() }
                  })
                ]
              }),
              Panel(h, {
                title: t("kit.table.loading"),
                children: [Skeleton(h, { lines: 4 }), Skeleton(h, { block: true, height: 48 })]
              }),
              Panel(h, {
                title: t("kit.table.error"),
                children: [ErrorState(h, { message: t("kit.state.unreachable"), onRetry: M.Retried() })]
              })
            )
          ]
        }),
        Section(h, {
          id: "lists",
          title: t("kit.section.lists.title"),
          text: t("kit.section.lists.text"),
          children: [
            Grid(h, { cols: 2 }).children(
              ListRows(h, {
                label: t("kit.section.lists.title"),
                columns: [
                  { key: "c", label: t("kit.col.player"), grow: true },
                  { key: "g", label: t("kit.filter.nameGames"), align: "right" },
                  { key: "w", label: t("kit.filter.nameWr"), align: "right" }
                ],
                rows: PLAYERS.slice(0, 5).map((p) => ({
                  key: p.id,
                  cells: [PlayerCell(h, p), String(p.games), `${num(p.winrate, 1)}${t("kit.unit.percent")}`],
                  href: "#kit"
                }))
              }),
              CompareRows(h, {
                label: t("kit.section.lists.title"),
                a: `${a.name}#${a.tag}`,
                b: `${c.name}#${c.tag}`,
                gap: t("kit.lists.gap"),
                groups: [{
                  key: "g",
                  label: t("kit.overlay.combat"),
                  rows: P_A.values.slice(0, 6).map((m, i) => ({
                    key: m.metric,
                    label: m.label,
                    a: m.pct,
                    b: P_C.values[i]?.pct ?? null,
                    ...(m.neutral === true ? { neutral: true } : {})
                  }))
                }]
              })
            )
          ]
        }),
        Section(h, {
          id: "example",
          title: t("kit.section.example.title"),
          text: t("kit.section.example.text"),
          children: [
            h.div.class("kit-compose").children(
              Sidebar(h, {
                brand: "Pinkward",
                onSearch: M.OpenedPalette(),
                open: b.drawer === true,
                onClose: M.ClosedDrawer(),
                sections: [
                  {
                    items: [
                      {
                        key: "players",
                        label: t("kit.nav.players"),
                        icon: "users",
                        href: "#players",
                        active: s.composedTab === "players",
                        count: PLAYERS.length
                      },
                      { key: "compare", label: t("kit.button.compare"), icon: "compare", href: "#compare" },
                      { key: "follows", label: t("kit.nav.follows"), icon: "star", href: "#watchlist", count: 67 }
                    ]
                  },
                  {
                    label: t("kit.nav.analysis"),
                    items: [{ key: "metrics", label: t("kit.nav.metrics"), icon: "chart", href: "#metrics" }, {
                      key: "lists",
                      label: t("kit.nav.lists"),
                      icon: "list",
                      href: "#lists",
                      count: 4
                    }]
                  },
                  {
                    label: t("kit.nav.system"),
                    items: [{ key: "settings", label: t("kit.tip.settings"), icon: "settings", href: "#settings" }]
                  }
                ]
              }),
              h.div.class("kit-compose-main").children(
                Topbar(h, {
                  onMenu: M.OpenedDrawer(),
                  crumbs: [{ label: t("kit.nav.players"), href: "#" }, { label: "SoloQ EUW" }],
                  actions: [
                    Button(h, { size: "sm", icon: "download", label: t("kit.example.export") }),
                    Button(h, {
                      variant: "primary",
                      size: "sm",
                      icon: "compare",
                      label: t("kit.button.compare"),
                      kbd: "C"
                    })
                  ]
                }),
                h.div.class("kit-compose-body").children(
                  h.div.class("kit-compose-tools").children(
                    FilterBar(h, {
                      key: "compose",
                      sticky: false,
                      chips: model.filters.map((f) => ({
                        key: f,
                        ...filterChip(f),
                        onRemove: M.RemovedFilter({ key: f })
                      })),
                      available: FILTER_ITEMS,
                      onAdd: (value) => M.AddedFilter({ value }),
                      onClear: M.ClearedFilters()
                    }),
                    Row(h, { gap: "sm" }).children(
                      SearchInput(h, {
                        label: t("kit.example.searchTable"),
                        placeholder: t("kit.example.search"),
                        value: s.q2 ?? "",
                        onInput: (value) => M.Typed({ key: "q2", value }),
                        onClear: M.Typed({ key: "q2", value: "" })
                      }),
                      Segmented(h, {
                        label: t("kit.field.period"),
                        size: "sm",
                        value: s.seg ?? "30",
                        options: [{ value: "14", label: t("kit.period.14") }, {
                          value: "30",
                          label: t("kit.period.30")
                        }, {
                          value: "60",
                          label: t("kit.period.60")
                        }],
                        onPick: pick("seg")
                      })
                    )
                  ),
                  Text(h, { tone: "faint" }).children(t("kit.example.players", { n: num(composed.length) })),
                  DataTable(h, {
                    key: "composed",
                    label: t("kit.example.table"),
                    columns: scoutingColumns,
                    rows: composed,
                    initialSort: { key: "pct0", desc: true },
                    onOpen: (id) => M.OpenedPlayer({ id }),
                    emptyTitle: t("kit.table.noPlayer"),
                    emptyText: t("kit.example.widen")
                  })
                )
              )
            )
          ]
        })
      ),
      CommandPalette(h, {
        open: b.palette === true,
        items: COMMANDS,
        onPick: (id) => M.PickedCommand({ id }),
        onClose: M.ClosedPalette()
      }),
      Dialog(h, {
        key: "dialog",
        open: b.dialog === true,
        title: t("kit.dialog.title"),
        description: t("kit.dialog.description"),
        size: "sm",
        onClose: M.ClosedDialog(),
        children: [
          Input(h, {
            label: t("kit.dialog.reason"),
            placeholder: t("kit.dialog.reasonPlaceholder"),
            value: s.reason,
            onInput: (value) => M.Typed({ key: "reason", value })
          })
        ],
        footer: [
          Button(h, { label: t("kit.dialog.cancel") }).on("click", M.ClosedDialog()),
          Button(h, { variant: "primary", label: t("kit.dialog.remove") }).on("click", M.ClosedDialog())
        ]
      }),
      Toasts(
        h,
        model.toasts.map((toast) => ({
          key: toast.key,
          text: toast.text,
          tone: toast.tone === "ok" ? "ok" as const : toast.tone === "error" ? "error" as const : "info" as const,
          onClose: M.ClosedToast({ key: toast.key }),
          ...(toast.tone === "ok"
            ? { action: { label: t("kit.toast.undo"), onClick: M.ClosedToast({ key: toast.key }) } }
            : {})
        }))
      )
    )
  }
})
