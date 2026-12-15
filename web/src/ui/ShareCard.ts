// The share card: a frame with three slots (header, body, footer) that accepts any component.
// Formats are presets read from the tokens (`--card-*`); the headers (`PlayerHeader`, `ComparisonHeader`)
// and the footer (`ContextFooter`) are ready-made slots. Everything is a single SVG: `ExportPngButton`
// exports it, like any other node of the page.
import { Command, Component, UiSchema } from "@effect/ui"
import { Html } from "@effect/ui/html"
import { Effect, Schema } from "effect"
import { Button } from "./Button.ts"
import { tok } from "./chart/index.ts"
import { exportNode } from "./exportPng.ts"
import { RankCrestSvg, rankLabel, type Role, RoleGlyph, type Tier } from "./Lol.ts"
import "./ShareCard.css"
import { num, t } from "../i18n/index.ts"

export interface CardFormat {
  readonly width: number
  readonly height: number
}

/** The presets: a name, two tokens. Adding a format means adding a line here and a token. */
const FORMATS: Record<string, string> = { square: "--card-h-square", portrait: "--card-h-portrait" }
export const cardFormat = (name: string): CardFormat => ({
  width: tok("--card-w"),
  height: tok(FORMATS[name] ?? "--card-h-square")
})

/** A header or footer slot: receives its position (`x`, `y`, `width`), renders an SVG node and its height. */
export type CardSlot = (
  at: { readonly x: number; readonly y: number; readonly width: number }
) => { readonly height: number; readonly node: unknown }
export type CardBody = (
  box: { readonly x: number; readonly y: number; readonly width: number; readonly height: number }
) => unknown

export const ShareCard = <M>(h: Html.H<M>, o: {
  readonly id: string
  readonly format: string | CardFormat
  readonly header?: (h: Html.H<M>) => CardSlot
  readonly body: CardBody
  readonly footer?: (h: Html.H<M>) => CardSlot
  readonly label: string
}) => {
  const { width: W, height: H } = typeof o.format === "string" ? cardFormat(o.format) : o.format
  const pad = tok("--card-pad")
  const inner = W - 2 * pad
  const head = o.header?.(h)({ x: pad, y: pad, width: inner })
  const foot = o.footer?.(h)({ x: pad, y: 0, width: inner })
  const top = pad + (head?.height ?? 0)
  const bottom = H - (foot?.height ?? 0)
  const placedFoot = o.footer?.(h)({ x: pad, y: bottom, width: inner })
  return h.el("svg").attr("class", "ui-card").attr("id", o.id).attr("viewBox", `0 0 ${W} ${H}`).attr("role", "img")
    .attr("aria-label", o.label).children(
      h.el("rect").attr("class", "ui-card-bg").attr("width", String(W)).attr("height", String(H)),
      head?.node as never,
      o.body({ x: pad, y: top + pad / 2, width: inner, height: bottom - top - pad }) as never,
      placedFoot?.node as never
    )
}

export interface ShareCardPlayer {
  readonly name: string
  readonly tag: string
  readonly role: Role
  readonly tier: Tier
  readonly division?: 1 | 2 | 3 | 4
  readonly lp: number
  /** A line under the name ("EUW, 30 derniers jours"). */
  readonly meta: string
}

/** A player banner: role, Riot ID, context line, crest and rank. `swatch`: the key of a comparison's stroke. */
const banner = <M>(
  h: Html.H<M>,
  p: ShareCardPlayer,
  at: { x: number; y: number; width: number },
  o: { swatch?: "solid" | "dashed"; crest?: number }
) => {
  const banner = tok("--card-banner")
  const icon = banner * 0.5
  const x0 = at.x + (o.swatch === undefined ? 0 : icon * 1.4)
  const crest = o.crest ?? banner * 0.34
  return h.el("g").children(
    o.swatch !== undefined &&
      h.el("line").attr("class", `ui-key ${o.swatch}`).attr("x1", String(at.x)).attr("x2", String(at.x + icon * 0.9))
        .attr("y1", String(at.y + banner * 0.36)).attr("y2", String(at.y + banner * 0.36)),
    h.el("g").attr("class", "ui-card-role").children(
      RoleGlyph(h, p.role, { size: icon, x: x0, y: at.y + banner * 0.12 })
    ),
    h.el("text").attr("class", "ui-card-name").attr("x", String(x0 + icon * 1.4)).attr(
      "y",
      String(at.y + banner * 0.44)
    ).children(p.name, h.el("tspan").attr("class", "ui-card-tag").children(`#${p.tag}`)),
    h.el("text").attr("class", "ui-card-meta").attr("x", String(x0 + icon * 1.4)).attr(
      "y",
      String(at.y + banner * 0.78)
    ).children(p.meta),
    RankCrestSvg(h, p.tier, {
      x: at.x + at.width - crest - banner * 1.5,
      y: at.y + banner * 0.4 - crest / 2,
      size: crest
    }),
    h.el("text").attr("class", "ui-card-rank").attr("x", String(at.x + at.width)).attr(
      "y",
      String(at.y + banner * 0.44)
    ).attr("text-anchor", "end").children(
      h.el("tspan").attr("class", "tier").children(rankLabel(p.tier, p.division)),
      h.el("tspan").attr("class", "lp").children(` ${t("rank.lp", { lp: num(p.lp) })}`)
    )
  )
}

/** A player's header. */
export const PlayerHeader = <M>(
  p: ShareCardPlayer,
  o: {
    /** The crest size in card units: when large, the emblem replaces the mini crest. */ readonly crest?: number
  } = {}
) =>
(h: Html.H<M>): CardSlot =>
(at) => ({
  height: tok("--card-banner") + tok("--card-pad") * 0.4,
  node: h.el("g").children(
    banner(h, p, at, { ...(o.crest === undefined ? {} : { crest: o.crest }) }),
    h.el("line").attr("class", "ui-card-rule").attr("x1", String(at.x)).attr("x2", String(at.x + at.width)).attr(
      "y1",
      String(at.y + tok("--card-banner") + 4)
    ).attr("y2", String(at.y + tok("--card-banner") + 4))
  )
})

/** Two or more players: stacked banners, the first with a solid stroke, the others dashed. */
export const ComparisonHeader = <M>(
  players: ReadonlyArray<ShareCardPlayer>,
  o: {
    /** The crest size in card units: when large, the emblem replaces the mini crest. */ readonly crest?: number
  } = {}
) =>
(h: Html.H<M>): CardSlot =>
(at) => {
  const b = tok("--card-banner")
  return {
    height: b * players.length + tok("--card-pad") * 0.4,
    node: h.el("g").children(
      players.map((p, i) =>
        banner(h, p, { ...at, y: at.y + i * b }, {
          swatch: i === 0 ? "solid" : "dashed",
          ...(o.crest === undefined ? {} : { crest: o.crest })
        }).key(`p${i}`)
      ),
      h.el("line").attr("class", "ui-card-rule").attr("x1", String(at.x)).attr("x2", String(at.x + at.width)).attr(
        "y1",
        String(at.y + b * players.length + 4)
      ).attr("y2", String(at.y + b * players.length + 4))
    )
  }
}

/** The footer: a context line, a hairline, the signature. */
export const ContextFooter = <M>(context: string) => (h: Html.H<M>): CardSlot => (at) => {
  const pad = tok("--card-pad")
  const total = tok("--card-footer")
  const logo = pad * 0.7
  return {
    height: total,
    node: h.el("g").children(
      h.el("text").attr("class", "ui-card-context").attr("x", String(at.x)).attr("y", String(at.y + total * 0.2))
        .children(context),
      h.el("line").attr("class", "ui-card-rule").attr("x1", String(at.x)).attr("x2", String(at.x + at.width)).attr(
        "y1",
        String(at.y + total * 0.4)
      ).attr("y2", String(at.y + total * 0.4)),
      h.el("rect").attr("class", "ui-card-logo").attr("x", String(at.x)).attr("y", String(at.y + total * 0.6)).attr(
        "width",
        String(logo)
      ).attr("height", String(logo)).attr("rx", "8"),
      h.el("text").attr("class", "ui-card-logo-p").attr("x", String(at.x + logo / 2)).attr(
        "y",
        String(at.y + total * 0.6 + logo / 2)
      ).attr("text-anchor", "middle").attr("dominant-baseline", "central").children("P"),
      h.el("text").attr("class", "ui-card-sign").attr("x", String(at.x + logo * 1.4)).attr(
        "y",
        String(at.y + total * 0.6 + logo / 2)
      ).attr("dominant-baseline", "central").children("Pinkward")
    )
  }
}

// ---- The export button ------------------------------------------------------------------
const ExportMsg = UiSchema.TaggedEnum({
  ClickedExport: {},
  SucceededExport: { failedImages: Schema.Number, totalImages: Schema.Number },
  FailedExport: { reason: Schema.String }
})

class ExportPng extends Command.Service<ExportPng>()("pinkward/ExportPng", {
  args: { target: Schema.String, filename: Schema.String },
  success: ExportMsg
}) {
  static readonly layer = this.toLayer(({ target, filename }) =>
    Effect.tryPromise({
      try: () => {
        const node = document.getElementById(target)
        if (node === null) throw new Error(t("export.node", { target }))
        return exportNode(node, filename)
      },
      catch: (e) => String(e)
    }).pipe(
      Effect.map((r) => ExportMsg.SucceededExport({ failedImages: r.failedImages, totalImages: r.totalImages })),
      Effect.catch((reason) => Effect.succeed(ExportMsg.FailedExport({ reason })))
    )
  )
}

const ExportBase = Html.component({
  name: "ExportPngButton",
  props: Schema.Struct({ target: Schema.String, filename: Schema.String, label: Schema.optional(Schema.String) }),
  model: Schema.Struct({ state: Schema.Literals(["idle", "working", "done", "error"]), note: Schema.String }),
  message: ExportMsg,
  restore: () => ({ state: "idle" as const, note: "" })
}).make({
  init: () => ({ state: "idle" as const, note: "" }),
  update: {
    ClickedExport: ($) =>
      $.evolve({ state: "working" as const, note: "" }).run(
        ExportPng.make({ target: $.props.target, filename: $.props.filename })
      ),
    SucceededExport: ($, { failedImages, totalImages }) =>
      $.evolve({
        state: "done" as const,
        note: failedImages > 0 ?
          t("export.partial", { failed: num(failedImages), total: num(totalImages) })
          : t("export.done")
      }),
    FailedExport: ($, { reason }) => $.evolve({ state: "error" as const, note: t("export.failed", { reason }) })
  },
  view: (h, model) =>
    h.span.class("ui-export").children(
      Button(h, { icon: "download", label: h.props.label ?? t("export.png"), pending: model.state === "working" }).on(
        "click",
        ExportMsg.ClickedExport()
      ),
      model.note !== "" &&
        h.span.class("ui-export-note").attr("role", model.state === "error" ? "alert" : "status").children(model.note)
    )
})

/** "Export as PNG": draws the node with `id` `target` (card, chart, anything) and downloads `filename`. */
export const ExportPngButton = ExportBase.pipe(Component.provide(ExportPng.layer))
