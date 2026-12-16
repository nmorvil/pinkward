// Dialogs: layer, backdrop and box. Focus, Escape, ARIA and the top layer come from @effect/ui-kit.
// Known pitfall: the kit's `<dialog>` is a 0 × 0 shell. The visible box is `popup`, placed in `viewport`.
import type { View } from "@effect/ui"
import { Dialog as KitDialog } from "@effect/ui-kit"
import { Html } from "@effect/ui/html"
import { t } from "../i18n/index.ts"
import { IconButton } from "./Button.ts"
import { ignore } from "./disclosure.ts"

type KitDialogParts = Parameters<Parameters<typeof KitDialog>[1]["view"]>[0]

/**
 * A dialog's frame: layer, backdrop, box. `content` receives the kit parts (`title`, `close`,
 * `initialFocus`...). Dialog and CommandPalette use it: the 0 by 0 shell pitfall is handled here, once.
 */
export const DialogFrame = <M, C extends View.Children<M>>(h: Html.H<M>, o: {
  readonly key?: string
  readonly open: boolean
  readonly onClose: M
  /** The box classes (`ui-pop ui-dialog`). */
  readonly popupClass: string
  readonly viewportClass: string
  readonly content: (d: KitDialogParts) => C
}) =>
  KitDialog(h, {
    ...(o.key === undefined ? {} : { key: o.key }),
    props: { open: o.open },
    onEmit: { RequestedOpen: ignore, RequestedClose: () => o.onClose, Settled: ignore },
    view: (d) =>
      h.div.children(
        d.portal(h.dialog)?.class("ui-layer").children(
          d.backdrop(h.div)?.class("ui-backdrop") ?? false,
          d.viewport(h.div).class(o.viewportClass).children(d.popup(h.div).class(o.popupClass).children(o.content(d)))
        ) ?? false
      )
  })

/** A centered dialog (full screen on phone). `open` is the page's; `onClose` gets Escape, outside press, cross. */
export const Dialog = <M, C extends View.Children<M>, F extends View.Children<M> = []>(h: Html.H<M>, o: {
  readonly key: string
  readonly open: boolean
  readonly title: string
  readonly description?: string
  readonly onClose: M
  /** A function: the content is built only while the dialog shows (a costly one, such as a card to export). */
  readonly children: C | (() => C)
  readonly footer?: F
  readonly size?: "sm" | "md"
}) =>
  DialogFrame(h, {
    key: o.key,
    open: o.open,
    onClose: o.onClose,
    viewportClass: "ui-dialog-viewport",
    popupClass: `ui-pop ui-dialog ${o.size ?? "md"}`,
    content: (d) => [
      h.div.class("ui-dialog-head").children(
        h.div.children(
          d.title(h.h2).class("ui-dialog-title").children(o.title),
          o.description !== undefined && d.description(h.p).class("ui-dialog-desc").children(o.description)
        ),
        d.close(IconButton(h, "x", t("dialog.close"), { size: "sm" }))
      ),
      h.div.class("ui-dialog-body").children(typeof o.children === "function" ? o.children() : o.children),
      o.footer !== undefined && h.div.class("ui-dialog-foot").children(o.footer)
    ]
  })
