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
import { ApiCategory, ApiMetric, catalog, viaApi } from "../data/api.ts"
import { ApiError, errorText } from "../data/errors.ts"
import { ErrorState, Skeleton } from "../ui/index.ts"

const Catalog = Schema.Struct({ metrics: Schema.Array(ApiMetric), categories: Schema.Array(ApiCategory) })

const Msg = UiSchema.TaggedEnum({
  Loaded: { catalog: Catalog },
  Failed: { error: ApiError },
  Retried: {}
})

// `catalog` is a request of `data/api.ts`: it needs the `Api` service (provided once at start-up), hence `viaApi`.
class LoadMetrics extends Command.Service<LoadMetrics>()("example/LoadMetrics", { args: {}, success: Msg }) {
  static readonly layer = this.toLayer(viaApi.effect(() =>
    catalog.fetch.pipe(
      Effect.map((c) => Msg.Loaded({ catalog: c })),
      Effect.catch((error) => Effect.succeed(Msg.Failed({ error })))
    )
  ))
}

const Page = Html.component({
  name: "MetricsPage",
  model: Schema.Struct({ catalog: Schema.NullOr(Catalog), error: Schema.NullOr(ApiError) }),
  message: Msg
}).make({
  init: ($) => $.set({ catalog: null, error: null }).run(LoadMetrics.make({})),
  update: {
    Loaded: ($, { catalog }) => $.evolve({ catalog }),
    Failed: ($, { error }) => $.evolve({ error }),
    Retried: ($) => $.set({ catalog: null, error: null }).run(LoadMetrics.make({}))
  },
  view: (h, { catalog, error }) =>
    error !== null
      ? ErrorState(h, { message: errorText(error), onRetry: Msg.Retried() })
      : catalog === null
      ? Skeleton(h, { lines: 6 })
      : h.div.children(
        catalog.categories.map((c) =>
          h.section.key(c.id).children(
            h.h2.children(c.label),
            h.ul.children(
              catalog.metrics.filter((m) => m.category === c.id).map((m) => h.li.key(m.metric).children(m.label))
            )
          )
        )
      )
})

export const MetricsPage = Page.pipe(Component.provide(LoadMetrics.layer))
