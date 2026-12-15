// An example page: the metric catalog, grouped by category. It is not registered; to see it at `#/metrics`, add to
// `PAGES` in `screens/pages.ts`:
//
//   {
//     path: "metrics",
//     label: () => "Metrics",
//     icon: "columns",
//     section: "library",
//     load: async () => {
//       const { MetricsPage } = await import("../examples/metricsPage.ts")
//       return (h) => MetricsPage(h, { key: "metrics" })
//     }
//   }
//
// A page is a self-contained Effect UI component (https://ui.effect.website): its model, its messages, an `update`
// for each message, a `view`, and its loads as Commands provided by a Layer. It reads the API through
// `data/api.ts` and draws with the library of `ui/` (see docs/ui.md). Its texts go through `t()` like every screen.
import { Command, Component, UiSchema } from "@effect/ui"
import { Html } from "@effect/ui/html"
import { Effect, Schema } from "effect"
import { metrics } from "../data/api.ts"
import { categoryIds, categoryLabel } from "../data/categories.ts"
import { ErrorState, Skeleton } from "../ui/index.ts"

const Row = Schema.Struct({ metric: Schema.String, label: Schema.String, category: Schema.String })

const Msg = UiSchema.TaggedEnum({
  Loaded: { rows: Schema.Array(Row) },
  Failed: { reason: Schema.String },
  Retried: {}
})

class LoadMetrics extends Command.Service<LoadMetrics>()("example/LoadMetrics", { args: {}, success: Msg }) {
  static readonly layer = this.toLayer(() =>
    Effect.tryPromise({ try: () => metrics(), catch: (e) => String(e) }).pipe(
      Effect.map((all) =>
        Msg.Loaded({ rows: all.map(({ category, label, metric }) => ({ metric, label, category })) })
      ),
      Effect.catch((reason) => Effect.succeed(Msg.Failed({ reason })))
    )
  )
}

const Page = Html.component({
  name: "MetricsPage",
  model: Schema.Struct({ rows: Schema.NullOr(Schema.Array(Row)), error: Schema.String }),
  message: Msg
}).make({
  init: ($) => $.set({ rows: null, error: "" }).run(LoadMetrics.make({})),
  update: {
    Loaded: ($, { rows }) => $.evolve({ rows }),
    Failed: ($, { reason }) => $.evolve({ error: reason }),
    Retried: ($) => $.set({ rows: null, error: "" }).run(LoadMetrics.make({}))
  },
  view: (h, model) =>
    model.error !== ""
      ? ErrorState(h, { message: model.error, onRetry: Msg.Retried() })
      : model.rows === null
      ? Skeleton(h, { lines: 6 })
      : h.div.children(
        categoryIds().map((c) =>
          h.section.key(c).children(
            h.h2.children(categoryLabel(c)),
            h.ul.children(
              model.rows!.filter((r) => r.category === c).map((r) => h.li.key(r.metric).children(r.label))
            )
          )
        )
      )
})

export const MetricsPage = Page.pipe(Component.provide(LoadMetrics.layer))
