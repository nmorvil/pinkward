// Tabs, keyboard-driven (arrows, home, end). The page shows the chosen tab's content.
import { Tabs as KitTabs } from "@effect/ui-kit"
import type { Html } from "@effect/ui/html"
import { Badge } from "./Badge.ts"

export interface TabItem {
  readonly value: string
  readonly label: string
  readonly count?: number
  readonly disabled?: boolean
}

export const Tabs = <M>(
  h: Html.H<M>,
  o: {
    readonly value: string
    readonly tabs: ReadonlyArray<TabItem>
    readonly onPick: (value: string) => M
    readonly key?: string
  }
) =>
  KitTabs(h, {
    ...(o.key === undefined ? {} : { key: o.key }),
    props: {
      value: o.value,
      tabs: o.tabs.map((t) => ({ value: t.value, ...(t.disabled === true ? { disabled: true } : {}) }))
    },
    onEmit: { Selected: ({ value }) => o.onPick(value) },
    view: (tabs) =>
      tabs.root(h.div.class("ui-tabs")).children(
        tabs.list(h.div.class("ui-tablist")).children(
          o.tabs.map((t) =>
            tabs.tab({ element: h.button.key(t.value).attr("type", "button").class("ui-tab"), value: t.value })
              .children(
                h.span.children(t.label),
                t.count !== undefined && Badge(h, String(t.count), { count: true })
              )
          )
        )
      )
  })
