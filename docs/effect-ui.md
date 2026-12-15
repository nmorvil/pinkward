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

3. **Side effects are Commands.** A load, a write to `localStorage`, a change of address: a `Command.Service` with a
   `layer` that runs the effect and answers with a message. `update` asks for it with `$.set(next).run(Load.make(...))`;
   the component gets its layers with `Component.provide(...)`. See `LoadMetrics` in
   `web/src/examples/metricsPage.ts`, or every load of the application in `web/src/screens/msg.ts`.

4. **Views are functions of `h`.** `h.div.class("x").children(...)`, `.on(event, message)`, `.attr(...)`, `.key(...)`
   for lists. Pinkward's library (`web/src/ui/`) is made of plain functions `(h, props) => node`, so they compose like
   any function: `Button(h, { label })`, `DataTable(h, { ... })`. `h.lazy(fn, ...args)` skips building a part whose
   arguments did not change (the screens use it to stay fast).

5. **A component is used like a view function**: `Kit(h, { key: "kit" })` draws the component and keeps its own state.

## Where this is in Pinkward

| What | Where |
| --- | --- |
| The application: its model, routes, messages, loads | `web/src/screens/App.ts`, `web/src/screens/msg.ts` |
| A self-contained screen (its own component) | `web/src/screens/pages.ts`, example in `web/src/examples/metricsPage.ts` |
| The blocks of the player sheet | `PLAYER_BLOCKS` in `web/src/screens/player.ts` |
| The UI library (buttons, tables, charts) | `web/src/ui/`, documented in `docs/ui.md`, shown at `#/kit` |
| Calls to the API | `web/src/data/api.ts` |
| Texts | `web/src/i18n/` (see `docs/ui.md`, "Text, languages and formats") |

How to add a screen or change the player sheet: `docs/GUIDE.md`, "Change the screens".
