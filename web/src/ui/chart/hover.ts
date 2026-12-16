// Hover and tooltip, common to all charts. On touch there is no hover: tapping a mark
// opens the tooltip, tapping elsewhere closes it. The `ChartFigure` component keeps the active index; the chart
// receives a `HoverApi` to hook its marks (`bind`) and reads `active` to highlight them.
import { UiSchema } from "@effect/ui"
import { Html } from "@effect/ui/html"
import { Schema } from "effect"
import { pctTone } from "../Percentile.ts"
import "./chart.css"
import { ordinal, t } from "../../i18n/index.ts"

export interface HoverApi {
  /** The active mark's index, or -1. */
  readonly active: number
  /** Hooks hover and touch onto a mark (returns the element). */
  // oxlint-disable-next-line typescript/no-explicit-any
  readonly bind: <E>(el: E, index: number) => E
  /** Hooks the close-on-touch onto the drawing's background. */
  readonly root: <E>(el: E) => E
}

/** Without hover (card to export): no mark is hooked. */
export const noHover: HoverApi = { active: -1, bind: (el) => el, root: (el) => el }

export interface Tip {
  /** The mark's position, in drawing units. */
  readonly x: number
  readonly y: number
  readonly title: string
  readonly lines?: ReadonlyArray<string>
  /** A percentile: colors the last line and the value. */
  readonly pct?: number | null
  /** No good side: the tooltip is not colored. */
  readonly neutral?: boolean
}

const Props = Schema.Struct({
  draw: Schema.Any,
  tip: Schema.Any,
  width: Schema.Number,
  height: Schema.Number,
  caption: Schema.optional(Schema.String),
  /** On phone, the drawing keeps its size and scrolls horizontally rather than shrinking. */
  scroll: Schema.optional(Schema.Boolean),
  className: Schema.optional(Schema.String),
  legend: Schema.optional(Schema.Any)
})
const Msg = UiSchema.TaggedEnum({
  EnteredMark: { index: Schema.Number },
  LeftMark: {},
  PressedBackground: {},
  Picked: { index: Schema.Number }
})
const Events = UiSchema.TaggedEnum({ Picked: { index: Schema.Number } })

const Base = Html.component({
  name: "ChartFigure",
  props: Props,
  model: Schema.Struct({ active: Schema.Number }),
  message: Msg,
  events: Events,
  restore: () => ({ active: -1 })
}).make({
  init: () => ({ active: -1 }),
  update: {
    EnteredMark: ($, { index }) => ($.model.active === index ? $.model : $.evolve({ active: index })),
    LeftMark: ($) => ($.model.active === -1 ? $.model : $.evolve({ active: -1 })),
    PressedBackground: ($) => ($.model.active === -1 ? $.model : $.evolve({ active: -1 })),
    Picked: ($, { index }) => $.emit(Events.Picked({ index }))
  },
  view: (h, model) => {
    const p = h.props
    const api: HoverApi = {
      active: model.active,
      bind: (el) => el,
      root: (el) => el
    }
    const bound: HoverApi = {
      ...api,
      // oxlint-disable-next-line typescript/no-explicit-any
      bind: ((el: any, index: number) =>
        el.on("mouseenter", () =>
          Msg.EnteredMark({ index })).on("mouseleave", () => Msg.LeftMark()).on("pointerdown", () =>
            Msg.EnteredMark({ index })).on("click", () =>
            Msg.Picked({ index }))) as HoverApi["bind"],
      // oxlint-disable-next-line typescript/no-explicit-any
      root: ((el: any) =>
        el.on("pointerdown", () => Msg.PressedBackground())) as HoverApi["root"]
    }
    const tip: Tip | undefined = model.active >= 0 ? (p.tip as (i: number) => Tip | undefined)(model.active) : undefined
    return h.figure.class(
      `ui-chart${p.scroll === true ? " scroll" : ""}${p.className === undefined ? "" : ` ${p.className}`}`
    ).children(
      h.div.class("ui-chart-plot").children(
        (p.draw as (h: Html.H<never>, api: HoverApi) => never)(h as never, bound),
        tip !== undefined &&
          h.div.class(
            `ui-pop ui-chart-tip${
              tip.pct === undefined || tip.pct === null
                ? ""
                : ` tone-${tip.neutral === true ? "none" : pctTone(tip.pct)}`
            }`
          ).attr("role", "status")
            .style({ left: `${(tip.x / p.width) * 100}%`, top: `${(tip.y / p.height) * 100}%` }).children(
              h.strong.children(tip.title),
              (tip.lines ?? []).map((l, i) => h.span.key(String(i)).class("mono").children(l)),
              tip.pct !== undefined && tip.pct !== null &&
                h.span.class("ui-chart-tip-pct").children(t("chart.percentile", { n: ordinal(Math.round(tip.pct)) }))
            )
      ),
      p.legend === undefined ? false : (p.legend as (h: Html.H<never>) => never)(h as never),
      p.caption !== undefined && h.figcaption.class("ui-chart-caption").children(p.caption)
    )
  }
})

/**
 * A chart figure with hover, tooltip and touch. `draw(h, hover)` renders the SVG (see `Chart`);
 * `tip(index)` describes the tooltip of mark `index`. `legend`: the content placed under the drawing.
 */
export const ChartFigure = <M>(h: Html.H<M>, o: {
  readonly key?: string
  readonly width: number
  readonly height: number
  // oxlint-disable-next-line typescript/no-explicit-any
  readonly draw: (h: Html.H<any>, hover: HoverApi) => unknown
  readonly tip?: (index: number) => Tip | undefined
  readonly caption?: string
  readonly scroll?: boolean
  readonly className?: string
  readonly onPick?: (index: number) => M
  /** The content placed under the drawing (a legend): `(h) => node`. */
  // oxlint-disable-next-line typescript/no-explicit-any
  readonly legend?: (h: Html.H<any>) => unknown
}) =>
  Base(h, {
    ...(o.key === undefined ? {} : { key: o.key }),
    props: {
      draw: o.draw,
      tip: o.tip ?? (() => undefined),
      width: o.width,
      height: o.height,
      ...(o.caption === undefined ? {} : { caption: o.caption }),
      ...(o.scroll === undefined ? {} : { scroll: o.scroll }),
      ...(o.className === undefined ? {} : { className: o.className }),
      ...(o.legend === undefined ? {} : { legend: o.legend })
    },
    onEmit: { Picked: ({ index }: { index: number }) => o.onPick?.(index) }
  } as never)
