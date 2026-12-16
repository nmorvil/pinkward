// The shell's view pieces: the lazy screens, the sidebar, the top bar's breadcrumb, the palette's lists and the legal
// notice. The shell's model, update and view composition live in `App.ts`; its Commands in `shell-commands.ts`.
import { Component } from "@effect/ui"
import { Html } from "@effect/ui/html"
import type { ApiChampionRef, ApiPlayer } from "../data/api.ts"
import { toRole } from "../data/derive.ts"
import { num, t } from "../i18n/index.ts"
import { SOURCE_URL } from "../project.ts"
import {
  championIconUrl,
  type CommandItem,
  type Crumb,
  Icon,
  ROLES,
  type SidebarItem,
  type SidebarSection
} from "../ui/index.ts"
import { pageAt, PAGES } from "./pages.ts"
import { AppRoute, EXPLORE, HOME, href, SCOUTING, type Search, WATCH } from "./routes.ts"

// The screens other than the table load on first use; hovering a row loads the sheet's ahead (`Prefetch`).
export const HomePage = Component.lazy("Home", () => import("./home.ts").then((m) => m.HomePage))
export const PlayerSheet = Component.lazy("PlayerSheet", () => import("./player.ts").then((m) => m.PlayerSheet))
export const ComparePage = Component.lazy("Compare", () => import("./compare.ts").then((m) => m.ComparePage))
export const WatchPage = Component.lazy("Watchlist", () => import("./watch.ts").then((m) => m.WatchPage))
export const ExplorePage = Component.lazy("Explore", () => import("./explore.ts").then((m) => m.ExplorePage))
export const MetricPage = Component.lazy("Metric", () => import("./metric.ts").then((m) => m.MetricPage))
export const CommandPalette = Component.lazy(
  "CommandPalette",
  () => import("../ui/CommandPalette.ts").then((m) => m.CommandPaletteComponent)
)

export const onScouting = (route: AppRoute) => route._tag === "Scouting" || route._tag === "NotFound"

/** The link to the source (the AGPL's offer). */
const source = <M>(h: Html.H<M>) =>
  h.a.class("app-source").attr("href", SOURCE_URL).attr("target", "_blank").attr("rel", "noopener").children(
    Icon(h, "code", { size: 14 }),
    t("app.source")
  )

/** The foot of the sidebar, which a phone opens from the menu: the source link only. */
export const SourceLink = <M>(h: Html.H<M>) => h.footer.class("app-legal").children(source(h))

/** Riot's legal notice and the link to the source, at the end of the pages that scroll (Home first). The scouting
 * table and the watchlist fill the screen. */
export const Legal = <M>(h: Html.H<M>) => h.footer.class("app-legal").children(source(h), h.p.children(t("legal.riot")))

/** The notice of the mock/demo mode: sample data and anonymized players, without taking space from the screens. */
export const DemoNotice = <M>(h: Html.H<M>) =>
  h.div.class("app-demo").attr("role", "note").children(
    h.span.class("app-demo-text").children(t("demo.notice")),
    h.a.class("app-source").attr("href", SOURCE_URL).attr("target", "_blank").attr("rel", "noopener").children(
      Icon(h, "code", { size: 12 }),
      t("demo.source")
    )
  )

/** The palette's screens: `go:<address>`. */
const SCREEN_ITEMS = (): ReadonlyArray<CommandItem> => [
  { id: `go:${href(HOME)}`, group: t("app.screens"), label: t("app.home"), icon: "home" },
  { id: `go:${href(SCOUTING)}`, group: t("app.screens"), label: t("app.scouting"), icon: "users" },
  { id: `go:${href(EXPLORE)}`, group: t("app.screens"), label: t("app.explore"), icon: "chart" },
  { id: `go:${href(WATCH)}`, group: t("app.screens"), label: t("app.watch"), icon: "star" },
  ...PAGES.map((p): CommandItem => ({
    id: `go:${href(AppRoute.Page({ params: { path: p.path } }))}`,
    group: t("app.screens"),
    label: p.label(),
    icon: p.icon
  }))
]

const itemsCache = new WeakMap<object, ReadonlyArray<CommandItem>>()
const playerItems = (players: ReadonlyArray<ApiPlayer>) => {
  let items = itemsCache.get(players)
  if (items === undefined) {
    itemsCache.set(
      players,
      items = players.map((p): CommandItem => ({
        id: `player:${p.puuid}`,
        group: t("app.players"),
        label: p.riot_id,
        sub: ROLES.find((r) => r.role === toRole(p.main_role))?.label ?? "",
        icon: "user"
      }))
    )
  }
  return items
}

const championCache = new WeakMap<object, ReadonlyArray<CommandItem>>()
/** The picker's list: "All champions" first when a champion is already chosen. */
const championItems = (champions: ReadonlyArray<ApiChampionRef>, chosen: boolean): ReadonlyArray<CommandItem> => {
  let items = championCache.get(champions)
  if (items === undefined) {
    championCache.set(
      champions,
      items = champions.map((c): CommandItem => ({
        id: `champion:${c.alias}`,
        group: t("scouting.champion"),
        label: c.name,
        ...(c.games === undefined ? {} : { sub: t("scouting.champion.games", { n: num(c.games) }) }),
        image: championIconUrl(c.id)
      }))
    )
  }
  return chosen
    ? [{ id: "champion:", group: t("scouting.champion"), label: t("scouting.champion.all"), icon: "x" }, ...items]
    : items
}

/** The sidebar entries of the pages of a section. */
const pageItems = (section: "main" | "library", route: AppRoute): ReadonlyArray<SidebarItem> =>
  PAGES.filter((p) => p.section === section).map((p) => ({
    key: p.path,
    label: p.label(),
    icon: p.icon,
    href: href(AppRoute.Page({ params: { path: p.path } })),
    active: route._tag === "Page" && route.params.path === p.path
  }))

/** The sidebar's sections: the scouting table, the watchlist and the pages. */
export const sidebarSections = (route: AppRoute, watchCount: number): ReadonlyArray<SidebarSection> =>
  ([
    {
      items: [
        {
          key: "home",
          label: t("app.home"),
          icon: "home",
          href: href(HOME),
          active: route._tag === "Home"
        },
        {
          key: "scouting",
          label: t("app.scouting"),
          icon: "users",
          href: href(SCOUTING),
          active: route._tag === "Scouting" || route._tag === "NotFound" || route._tag === "Player" ||
            route._tag === "Compare"
        },
        {
          key: "explore",
          label: t("app.explore"),
          icon: "chart",
          href: href(EXPLORE),
          active: route._tag === "Explore"
        },
        {
          key: "watch",
          label: t("app.watch"),
          icon: "star",
          href: href(WATCH),
          active: route._tag === "Watch",
          ...(watchCount === 0 ? {} : { count: watchCount })
        },
        ...pageItems("main", route)
      ]
    },
    { label: t("app.library"), items: pageItems("library", route) }
  ] satisfies ReadonlyArray<SidebarSection>).filter((s) => s.items.length > 0)

/** The top bar's breadcrumb. */
export const crumbs = (
  route: AppRoute,
  nameOf: (id: string) => string,
  metricName: (id: string) => string
): ReadonlyArray<Crumb> =>
  onScouting(route)
    ? [{ label: t("app.scouting") }]
    : route._tag === "Home"
    ? [{ label: t("app.home") }]
    : route._tag === "Watch"
    ? [{ label: t("app.watch") }]
    : route._tag === "Explore"
    ? [{ label: t("app.explore") }]
    : route._tag === "Metric"
    ? [{ label: t("app.metric") }, { label: metricName(route.params.id) }]
    : route._tag === "Page"
    ? [{ label: pageAt(route.params.path)?.label() ?? "" }]
    : route._tag === "Player"
    ? [{ label: t("app.scouting"), href: href(SCOUTING) }, { label: nameOf(route.params.id) }]
    : [{ label: t("app.scouting"), href: href(SCOUTING) }, {
      label: t("compare.title", { a: nameOf(route.params.a), b: nameOf(route.params.b) })
    }]

/** The command palette's items and placeholder for its mode. */
export const paletteProps = (
  palette: string,
  search: Search,
  champions: ReadonlyArray<ApiChampionRef>,
  directory: ReadonlyArray<ApiPlayer>
) => ({
  items: palette === "champion"
    ? championItems(champions, (search.champion ?? "") !== "")
    : [...(palette === "go" ? SCREEN_ITEMS() : []), ...playerItems(directory)],
  placeholder: palette === "champion"
    ? t("scouting.champion.placeholder")
    : palette === "go"
    ? t("palette.placeholder")
    : t("compare.pick")
})
