// Navigation: Linear-style sidebar, top bar with breadcrumb, tabs.
import type { View } from "@effect/ui"
import type { Html } from "@effect/ui/html"
import { Badge } from "./Badge.ts"
import { IconButton, Kbd } from "./Button.ts"
import { Icon, type IconName } from "./Icon.ts"
import "./Nav.css"
import { t } from "../i18n/index.ts"

export interface SidebarItem {
  readonly key: string
  readonly label: string
  readonly icon: IconName
  readonly href: string
  readonly count?: number
  readonly active?: boolean
}
export interface SidebarSection {
  readonly label?: string
  readonly items: ReadonlyArray<SidebarItem>
}

/** The sidebar: the brand, the search (⌘K), sections of items with counters, a footer. */
export const Sidebar = <M, F extends View.Children<M> = []>(h: Html.H<M>, o: {
  readonly brand: string
  readonly sections: ReadonlyArray<SidebarSection>
  readonly onSearch?: M
  readonly footer?: F
  /** Under 900 px, the bar becomes a drawer: `open` shows it, `onClose` closes it (backdrop, Escape, cross, link). */
  readonly open?: boolean
  readonly onClose?: M
}) =>
  h.div.class(o.open === true ? "ui-sidebar-wrap open" : "ui-sidebar-wrap").children(
    h.nav.class("ui-sidebar").attr("aria-label", t("nav.main"))
      .on("keydown", ({ key }) => (key === "Escape" && o.open === true ? o.onClose : undefined))
      .children(
        h.div.class("ui-sidebar-brand").children(
          h.span.class("ui-sidebar-logo").attr("aria-hidden", "true").children("P"),
          h.span.class("ui-sidebar-name").children(o.brand),
          o.onClose !== undefined &&
            IconButton(h, "x", t("nav.close"), { size: "sm", className: "ui-sidebar-close" }).on("click", o.onClose)
        ),
        o.onSearch !== undefined &&
          h.button.attr("type", "button").class("ui-sidebar-search").on("click", o.onSearch).children(
            Icon(h, "search", { size: 14 }),
            h.span.class("ui-sidebar-search-label").children(t("field.search")),
            Kbd(h, "⌘K")
          ),
        h.div.class("ui-sidebar-scroll").children(
          o.sections.map((s, i) =>
            h.div.key(s.label ?? `s${i}`).class("ui-sidebar-section").children(
              s.label !== undefined && h.p.class("ui-sidebar-label ui-overline").children(s.label),
              s.items.map((it) =>
                h.a.key(it.key).class("ui-sidebar-item").attr("href", it.href).attr(
                  "aria-current",
                  it.active === true ? "page" : undefined
                )
                  .on("click", () => o.onClose)
                  .children(
                    Icon(h, it.icon, { size: 15 }),
                    h.span.class("ui-sidebar-text").children(it.label),
                    it.count !== undefined && Badge(h, String(it.count), { count: true })
                  )
              )
            )
          )
        ),
        o.footer !== undefined && h.div.class("ui-sidebar-footer").children(o.footer)
      ),
    o.onClose !== undefined && h.div.class("ui-sidebar-scrim").attr("aria-hidden", "true").on("click", o.onClose)
  )

export interface Crumb {
  readonly label: string
  readonly href?: string
}

/** The top bar: the breadcrumb on the left, the actions on the right. */
export const Topbar = <M, A extends View.Children<M> = []>(
  h: Html.H<M>,
  o: {
    readonly crumbs: ReadonlyArray<Crumb>
    readonly actions?: A /** Under 900 px: the button that opens the sidebar drawer. */
    readonly onMenu?: M
  }
) =>
  h.header.class("ui-topbar").children(
    o.onMenu !== undefined &&
      IconButton(h, "menu", t("nav.open"), { className: "ui-topbar-menu" }).on("click", o.onMenu),
    h.nav.class("ui-crumbs").attr("aria-label", t("nav.breadcrumb")).children(
      h.ol.children(
        o.crumbs.map((c, i) => {
          const last = i === o.crumbs.length - 1
          return h.li.key(`${i}-${c.label}`).class(last ? "last" : "").children(
            i > 0 && Icon(h, "chevron-right", { size: 12 }),
            c.href !== undefined && !last
              ? h.a.attr("href", c.href).children(c.label)
              : h.span.attr("aria-current", last ? "page" : undefined).children(c.label)
          )
        })
      )
    ),
    o.actions !== undefined && h.div.class("ui-topbar-actions").children(o.actions)
  )
