// Passing messages: the bottom-right stack, closed by the page once their delay has passed.
import type { Html } from "@effect/ui/html"
import { Button, IconButton } from "./Button.ts"
import { Icon } from "./Icon.ts"
import "./Overlays.css"
import { t } from "../i18n/index.ts"

export interface ToastItem<M> {
  readonly key: string
  readonly text: string
  readonly tone?: "info" | "ok" | "error"
  readonly action?: { readonly label: string; readonly onClick: M }
  readonly onClose: M
}

/** The message stack, bottom right. The page removes a message once its delay has passed. */
export const Toasts = <M>(h: Html.H<M>, items: ReadonlyArray<ToastItem<M>>) =>
  h.div.class("ui-toasts").attr("aria-live", "polite").children(
    items.map((item) =>
      h.div.key(item.key).class(`ui-pop ui-toast ${item.tone ?? "info"}`).attr(
        "role",
        item.tone === "error" ? "alert" : "status"
      ).children(
        Icon(h, item.tone === "error" ? "alert" : item.tone === "ok" ? "check" : "info", { size: 14 }),
        h.span.class("ui-toast-text").children(item.text),
        item.action !== undefined &&
          Button(h, { size: "sm", variant: "ghost", label: item.action.label }).on("click", item.action.onClick),
        IconButton(h, "x", t("toast.close"), { size: "sm" }).on("click", item.onClose)
      )
    )
  )
