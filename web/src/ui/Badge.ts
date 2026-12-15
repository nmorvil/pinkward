// A neutral badge: a short label ("Suivi", "Nouveau") or a counter (`count`, in mono digits).
// No color.
import type { Html } from "@effect/ui/html"
import "./Badge.css"

export const Badge = <M>(
  h: Html.H<M>,
  label: string,
  o: { readonly outline?: boolean; readonly count?: boolean } = {}
) =>
  h.span.class(
    ["ui-badge", o.outline === true && "outline", o.count === true && "count mono"].filter(Boolean).join(" ")
  ).children(label)
