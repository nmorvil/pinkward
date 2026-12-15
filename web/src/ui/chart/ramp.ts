// A sequential colour ramp (`--density-1` to `--density-5`): the class of a step, and its legend.
import type { Html } from "@effect/ui/html"

export const STEPS = 5

/** The class (`d-1` to `d-5`) of `value` on a scale from 0 to `max`; square-root spacing so sparse cells stay visible. */
export const rampClass = (value: number, max: number) =>
  `d-${Math.min(STEPS, 1 + Math.floor(Math.sqrt(Math.max(0, value) / (max || 1)) * STEPS * 0.999))}`

/** The ramp as a small legend: `low` and `high` labels around the steps. */
export const Ramp = <M>(h: Html.H<M>, o: { readonly low: string; readonly high: string }) =>
  h.div.class("ui-ramp").children(
    h.span.children(o.low),
    Array.from({ length: STEPS }, (_, i) => h.i.key(String(i)).class(`d-${i + 1}`).attr("aria-hidden", "true")),
    h.span.children(o.high)
  )
