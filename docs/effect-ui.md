# Effect UI in Pinkward

The interface is written with [Effect UI](https://ui.effect.website), a frontend library built on
[Effect](https://effect.website). This page is the short version of what you need to change Pinkward's screens. The
official references:

- [ui.effect.website](https://ui.effect.website): overview and interactive walkthrough;
- [github.com/Effect-TS/ui](https://github.com/Effect-TS/ui): the source, the README's quick start, and
  [`LLMS.md`](https://github.com/Effect-TS/ui/blob/main/LLMS.md), the full guide with worked examples;
- [effect.website/docs](https://effect.website/docs): Effect itself (`Effect`, `Schema`, `Layer`).

Effect UI is experimental and not on npm yet: Pinkward builds with a snapshot kept in `web/vendor/` (see its
README to move to a newer one).

## The model in five ideas

1. **A component is a small Elm Architecture program.** It declares its `model` and its `message`s with `Schema`,
   handles each message in a pure `update`, and draws its model in a `view`:

   ```ts
   const Counter = Html.component({ name: "Counter", model: Schema.Struct({ n: Schema.Number }), message: Msg })
     .make({
       init: () => ({ n: 0 }),
       update: { Clicked: ($) => $.evolve({ n: (n) => n + 1 }) },
       view: (h, model) => h.button.on("click", Msg.Clicked()).children(String(model.n))
     })
   ```

2. **Messages are tagged unions** (`UiSchema.TaggedEnum({ Clicked: {}, Loaded: { rows: ... } })`). A view never
   changes state: it emits messages (`.on("click", Msg.Clicked())`), and `update` returns the next model.

3. **Side effects are Commands and Subscriptions.** A load, a write to the watchlist's storage, a change of address:
   a `Command.Service` with a `layer` that runs the effect and answers with a message. `update` asks for it with
   `$.set(next).run(Load.make(...))`; the component gets its layers with `Component.provide(...)`. Work that follows
   the props or the model (the rows of the filters on screen) is a Subscription keyed on what it depends on:
   `Subscription.make("list", [key], () => stream)` starts again when the key changes. See `LoadMetrics` in
   `web/src/examples/metricsPage.ts`, and the subscriptions of `ScoutingPage` in `web/src/screens/scouting.ts`.

4. **Views are functions of `h`.** `h.div.class("x").children(...)`, `.on(event, message)`, `.attr(...)`, `.key(...)`
   for lists. Pinkward's library (`web/src/ui/`) is made of plain functions `(h, props) => node`, so they compose like
   any function: `Button(h, { label })`, `DataTable(h, { ... })`. `h.lazy(fn, ...args)` skips building a part whose
   arguments did not change (the screens use it to stay fast).

5. **A component is used like a view function**: `Kit(h, { key: "kit" })` draws the component and keeps its own state.
   It takes `props`, and answers its parent with `events` (`$.emit(...)`), mapped to the parent's messages by
   `onEmit`. A parent never sends a child a message: a request to a child is a prop.

## Routes, data and errors

- **Routes** are a `Route.union` in `web/src/screens/routes.ts`, read and written by Effect UI's Router in the
  address's fragment (`BrowserRouter.layerHash`: `#/player/<puuid>`). Build a link with `href(playerRoute(id))`, never
  by hand; navigate with `Router.push(AppRoute, route)`. The shell (`App.ts`) holds the route and passes each screen
  what it needs.
- **Data** comes from `web/src/data/api.ts`: each request (`players(q)`, `player(puuid, q)`, `catalog`...) is a
  `Resource` with `fetch` (an Effect needing the `Api` service), `peek` (the cached answer, at once) and `swr` (a
  stream: the cached answer, then the server's when it changed). `Api` has two layers, `ApiLive` (the server) and
  `ApiMock` (`?mock=1`, the snapshot in `web/src/mock/`), chosen in `main.ts`. A command handler that asks the API
  is wrapped in `viaApi.effect(...)` or `viaApi.stream(...)`.
- **Answers are validated**: every shape is a Schema in `web/src/data/schema.ts` (types derive from them), decoded once
  when it arrives. A failure is a tagged error of `web/src/data/errors.ts` (`HttpError`, `DecodeError`,
  `NetworkError`, `Aborted`); a screen keeps it in its model and shows `ErrorState` with `errorText(error)`.

## Where this is in Pinkward

| What | Where |
| --- | --- |
| The shell: model, update, view composition | `web/src/screens/App.ts` |
| The shell's views: lazy screens, sidebar, top bar, palette wiring, legal notice | `web/src/screens/shell.ts` |
| The shell's Commands and mounts (catalog, ratings, watchlist, prefetch, toast timer, parked screen) | `web/src/screens/shell-commands.ts` |
| The addresses | `web/src/screens/routes.ts` |
| The screens (components) | `home.ts`, `scouting.ts`, `explore.ts`, `metric.ts`, `player.ts`, `compare.ts`, `watch.ts`, `rating.ts` in `web/src/screens/` |
| A self-contained screen (its own component) | `web/src/screens/pages.ts`, example in `web/src/examples/metricsPage.ts` |
| The blocks of the player sheet | `PLAYER_BLOCKS` in `web/src/screens/player.ts` |
| The UI library (buttons, tables, charts) | `web/src/ui/`, documented in `docs/ui.md`; `npm run dev`, then `#/kit` (not in production builds) |
| Calls to the API, their Schemas and errors | `web/src/data/api.ts`, `schema.ts`, `errors.ts` |
| Mounting and the platform layers (router, API, storage) | `web/src/main.ts` |
| Unit tests (`npm test`, vitest and `@effect/vitest`) | `*.test.ts` next to the code |
| Texts | `web/src/i18n/` (see `docs/ui.md`, "Text, languages and formats") |

How to add a screen or change the player sheet: `docs/GUIDE.md`, "Change the screens".
