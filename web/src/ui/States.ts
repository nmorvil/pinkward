// The states: empty, pending (skeleton) and error.
import type { Html } from "@effect/ui/html"
import { Button } from "./Button.ts"
import { Icon, type IconName } from "./Icon.ts"
import "./States.css"
import { t } from "../i18n/index.ts"

export interface StateAction<M> {
  readonly label: string
  readonly onClick: M
  readonly icon?: IconName
  readonly pending?: boolean
}

/** An empty state: an icon, a title, a sentence, an optional action. `role: "alert"` for an error. */
export const EmptyState = <M>(
  h: Html.H<M>,
  o: {
    readonly icon?: IconName
    readonly title: string
    readonly text?: string
    readonly action?: StateAction<M>
    readonly role?: "alert"
  }
) =>
  h.div.class("ui-state").attr("role", o.role).children(
    h.span.class("ui-state-icon").children(Icon(h, o.icon ?? "list", { size: 18 })),
    h.p.class("ui-state-title").children(o.title),
    o.text !== undefined && h.p.class("ui-state-text").children(o.text),
    o.action !== undefined &&
      Button(h, {
        label: o.action.label,
        size: "sm",
        ...(o.action.icon === undefined ? {} : { icon: o.action.icon }),
        ...(o.action.pending === undefined ? {} : { pending: o.action.pending })
      }).on("click", o.action.onClick)
  )

/** An error: the message and "Retry" (an empty state as an alert). */
export const ErrorState = <M>(
  h: Html.H<M>,
  o: { readonly title?: string; readonly message: string; readonly onRetry: M; readonly retrying?: boolean }
) =>
  EmptyState(h, {
    icon: "alert",
    role: "alert",
    title: o.title ?? t("states.error"),
    text: o.message,
    action: { label: t("states.retry"), icon: "refresh", onClick: o.onRetry, pending: o.retrying === true }
  })

/** A pulsing gray bar: the building block of all skeletons (`width` in percent). */
export const SkeletonBar = <M>(h: Html.H<M>, width = 100) =>
  h.i.class("ui-skel").attr("aria-hidden", "true").style({ width: `${width}%` })

/** A skeleton: `lines` bars, the last one shorter, or a block. */
export const Skeleton = <M>(
  h: Html.H<M>,
  o: { readonly lines?: number; readonly block?: boolean; readonly height?: number } = {}
) =>
  o.block === true
    ? h.div.class("ui-skel block").attr("aria-hidden", "true").style({ height: `${o.height ?? 64}px` })
    : h.div.class("ui-skel-lines").attr("role", "status").attr("aria-label", t("states.loading")).children(
      Array.from({ length: o.lines ?? 3 }, (_, i) => i).map((i, _n, all) =>
        SkeletonBar(h, i === all.length - 1 ? 55 : 100).key(String(i))
      )
    )
