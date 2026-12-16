# UI library (`web/src/ui/`)

Effect UI, dark, black and white. Colour is reserved for percentiles (`pctTone`) and wins and losses. The showcase (`web/src/kit/`) shows every component in its states: run `npm run dev` in `web/` and open `#/kit`. It is a development tool, left out of the production build (`import.meta.env.DEV` in `screens/pages.ts`); `npm run captures` builds it in development mode (`dist-kit/`) to take its screenshots.

## Layout

```
web/src/
  design/tokens.css     every value: colours, sizes, radii, motion, charts, cards, touch
  design/base.css       reset, typography, focus
  i18n/                 the typed dictionary, `t()`, number and date formats (see "Text, languages and formats")
  ui/                   components: one .ts (and its .css) per component, exported by ui/index.ts
  ui/chart/             chart primitives (scales, polar, marks, axes, hover, legend, frame)
  ui/*.ts               charts (RadarChart, Swarm, Pizza, PercentileBars, Histogram, ScatterChart, MapChart,
                        Heatmap, PointCloud), cards (ShareCard) and PNG export
  kit/                  the #/kit showcase and its sample data (development only)
  data/, screens/       the API and the application's screens, outside the library (see docs/effect-ui.md)
```

- **Tokens**: TypeScript contains no colour, font size, stroke width or radius. It reads tokens (`tok("--chart-mark-r")`
  from `ui/chart/token.ts`) or sets classes.
- **Primitives** (`ui/chart/`): stateless functions that render SVG. `scale.ts` (linear, band, angle, histogram),
  `polar.ts` (point, sector, polygon, arc), `marks.ts` (dot, bar, shape, polygon, line, segment, text, player marks),
  `axis.ts` and `axisY.ts` (axes, ticks, grid, rings), `labels.ts` and `place.ts` (labels without overlap, in one
  or two dimensions), `bin.ts` (median, trend line, hexagonal bins), `ramp.ts` (sequential colour ramp), `legend.ts`,
  `frame.ts` (the SVG frame), `hover.ts` (hover, touch and tooltip), `data.ts` (common data format).
- **Components** are assemblies of primitives and of smaller components. A large component never copies markup or style
  from a small one (the rank crest goes through `RankCrest`, counters through `Badge`, buttons through `Button`,
  floating surfaces through `ui-pop`).
- **Formatting**: `npm run fmt` (dprint, 120 columns); `npm run fmt:check` verifies.

## Changing the theme

1. A colour, a size or a radius: change the token in `design/tokens.css`. Nothing else.
2. The percentile scale: the five `--pct-N` and the ink drawn on them, `--pct-N-ink`. The sequential ramp for
   densities is `--density-1` to `--density-5`.
3. Charts: text sizes (`--chart-text*`), dots and marks (`--chart-dot-r`, `--chart-mark-r`), strokes
   (`--chart-stroke*`), frame sizes (`--chart-w`, `--chart-radar-*`, `--chart-pizza-*`, `--chart-map-size`),
   the point cloud (`--chart-plane-*` and the `--role-*` palette).
4. Cards: `--card-w`, `--card-h-square`, `--card-h-portrait`, `--card-pad`, `--card-zoom`. One more format is one token
   and one line in `FORMATS` (`ShareCard.ts`).
5. Phones: `--chart-zoom` enlarges chart text when the drawing is scaled down; touch screens (`pointer: coarse`) enlarge
   targets (`--control-*`, `--row-h`).

## Rule: an option for a setting, a composition for a choice

- **An option** for a simple setting: a size, a colour, show or hide (`RankBadge size`, `label: false`).
- **A composition** (a slot or a render function) as soon as you choose **what to draw**: a player's mark, a card's
  header, a card's body, a legend. No variant options (`marker: "initial" | "champion"`).

## Filter bar

Every screen with filters uses `FilterBar` (`web/src/ui/Chip.ts`), directly under its page title. Its named slots fix
the order and the size (`size: "sm"` for every control):

1. `period`: always first, on every screen;
2. `role`, `rank` (rank or LP), `champion`: the scope filters;
3. `filters`: extra scope controls such as watched or tracked;
4. `view`: the view options at the end (axes, rating, category).

Below the controls, `chips` shows every active filter as a removable chip (`FilterChip`: `key`, `name`, `value`,
`onRemove`, optional `edit` panel). `onClear` shows Clear as soon as a chip is set; `available` and `onAdd` add the
generic "+ Filter" menu for screens that need it. A screen computes its chips from its state: removing a chip clears
that filter, Clear resets the scope filters (period and view options keep their values).

The bar is sticky under the title (`sticky: false` only in the showcase) and full-bleed in the page's padding. On a
phone its control row and its chip row scroll horizontally instead of stacking into several lines.

```ts
FilterBar(h, {
  period: Segmented(h, { label: t("scouting.period"), size: "sm", value: period, options, onPick: Msg.PickedPeriod }),
  role: Segmented(h, { label: t("explore.role"), size: "sm", value: explore.role, options, onPick: Msg.PickedRole }),
  rank: Select(h, { key: "tier", label: t("explore.tier"), size: "sm", value: explore.tier, items, onPick: Msg.PickedTier }),
  filters: Button(h, { size: "sm", icon: "star", label: t("explore.tracked"), pressed: trackedOnly }).on("click", Msg.ToggledTracked()),
  view: [Select(h, { key: "x", label: t("explore.axis.x"), size: "sm", value: x, items, onPick: Msg.PickedX })],
  chips,
  onClear: Msg.ClearedFilters()
})
```

## A common data format

`chart/data.ts`: a `Metric` (`metric`, `label`, `value`, `pct`, `unit`, `group`, `min`, `max`) and a `Series`
(`player`, `values`). The radar, the pizza and the bar list read the same `Series`: switching chart is switching a
component name. `kit/charts.ts` builds a twelve-metric profile once (`profile(p)`) and derives the charts from it.

## Player marks

A chart that places players (the swarm, the scatter plot, the map) takes a render function
`mark: (h, at, datum, state) => element`, where `state` gives `active` (hover), `highlight` and `size` (the radius the
chart wants, read from a token). The library provides `InitialMark` (a circle with the first letter of the name, the
default), `DotMark` and `ChampionMark`. A custom mark:

```ts
// A square, white when the player is highlighted.
const SquareMark: Mark = (h, at, _datum, s) =>
  h.el("rect").attr("class", s.highlight ? "ui-bar hi" : "ui-bar muted")
    .attr("x", String(at.x - s.size)).attr("y", String(at.y - s.size))
    .attr("width", String(2 * s.size)).attr("height", String(2 * s.size))

SwarmChart(h, { options: { ...options, mark: SquareMark } })
```

The chart does not change. To keep a datum about the player (a champion, a rank), put it in the point's `data` and read
it in the mark (see `ChampionMark`).

## Selects and picks

`Select` items are `{ value, label, hint?, icon? }`: `icon` is an optional image URL drawn before the label in the
menu and in the trigger for the current value, as a fixed 18 px rounded, lazily loaded, decorative (`alt=""`) box. A
champion pick passes `championIconUrl(id)` (`Lol.ts`, CommunityDragon by champion id). The command palette's
`CommandItem` has the same optional `image` URL, taking the place of its inline `icon`; the champion picker and the
player sheet's champion filter use both.

## Rank

Three bricks: `RankCrest` (the crest: an inline mini SVG when small, the emblem `public/ranks/*.webp` from
`--crest-emblem-min` up), `RankLabel` ("D2 98 LP") and `RankBadge`, which assembles both (`size`, `label: false`). For
anything else, compose the two bricks. Crests come from CommunityDragon: mini crests are inlined in `rankCrests.ts`,
emblems are cropped and reduced to 160 px WebP.

## Share cards

`ShareCard` is a frame with three slots: `header`, `body`, `footer`. The headers (`PlayerHeader`, `ComparisonHeader`)
and the footer (`ContextFooter`) are ready-made slots; the body is any function `(box) => SVG`, for example
`(box) => radarSvg(h, o, noHover, box)`. Square and portrait are presets (`format: "square"`). `ExportPngButton`
exports any node of the page by its `id` (SVG or HTML): fonts and images are copied into the image.

## Writing a new chart

A chart is a function `xxxSvg(h, data, hover, place)` that assembles primitives in a `Chart`, and a component `Xxx`
that wraps it in `ChartFigure` (hover, tooltip, touch). Example, the sorted list of percentile bars
(`ui/PercentileBars.ts`):

```ts
import type { Html } from "@effect/ui/html"
import { num, t } from "../i18n/index.ts"
import {
  AxisX,
  band,
  Bar,
  byPct,
  Chart,
  ChartFigure,
  fmtValue,
  type HoverApi,
  linear,
  noHover,
  type Place,
  type Series,
  textSize,
  type Tip,
  tok,
  Txt
} from "./chart/index.ts"

const geo = (s: Series) => {
  const W = tok("--chart-bars-w")
  const label = W * 0.3
  const rows = byPct(s.values)
  const H = rows.length * tok("--chart-bars-row") + textSize() * 4
  const y = band(rows.map((m) => m.metric), [0, H - textSize() * 4])
  return { W, H, label, rows, y, x: linear([0, 100], [label, W - tok("--chart-pad") * 1.6]) }
}

export const barsSvg = <M>(h: Html.H<M>, s: Series, hover: HoverApi = noHover, place?: Place) => {
  const g = geo(s)
  return Chart(h, {
    width: g.W,
    height: g.H,
    hover,
    ...(place === undefined ? {} : { place }),
    label: t("chart.titled", {
      title: s.player,
      text: g.rows.map((m) => t("chart.metric", { label: m.label, pct: num(Math.round(m.pct ?? 0)) })).join(", ")
    }),
    children: [
      AxisX(h, { scale: g.x, y: g.H - textSize() * 3, gridTop: 0, count: 4 }),
      g.rows.map((m, i) =>
        hover.bind(h.el("g").key(m.metric), i).children(
          Txt(h, {
            x: g.label - tok("--chart-label-gap"),
            y: g.y(m.metric) + g.y.size / 2,
            anchor: "end",
            className: "strong",
            children: m.label
          }),
          Bar(h, { x: g.x(0), y: g.y(m.metric), width: g.x(100) - g.x(0), height: g.y.size, className: "track" }),
          Bar(h, {
            x: g.x(0),
            y: g.y(m.metric),
            width: g.x(m.pct ?? 0) - g.x(0),
            height: g.y.size,
            tone: m.pct,
            ...(hover.active === i ? { className: "on" } : {})
          }),
          Txt(h, {
            x: g.x(100) + tok("--chart-label-gap"),
            y: g.y(m.metric) + g.y.size / 2,
            className: "value",
            tone: m.pct,
            children: num(Math.round(m.pct ?? 0))
          })
        )
      )
    ]
  })
}

export const PercentileBars = <M>(
  h: Html.H<M>,
  o: { readonly series: Series; readonly key?: string; readonly caption?: string }
) => {
  const g = geo(o.series)
  const tip = (i: number): Tip => {
    const m = g.rows[i]!
    return { x: g.x(m.pct ?? 0), y: g.y(m.metric), title: m.label, lines: [fmtValue(m)], pct: m.pct }
  }
  return ChartFigure(h, {
    ...(o.key === undefined ? {} : { key: o.key }),
    width: g.W,
    height: g.H,
    draw: (hh, hover) => barsSvg(hh, o.series, hover),
    tip,
    ...(o.caption === undefined ? {} : { caption: o.caption })
  })
}
```

Step by step:

1. **Data**: a `Series` (or your own type).
2. **Scales**: `linear([0, 100], [x0, x1])`, `band(keys, [y0, y1])`.
3. **Marks**: `Bar`, `Dot`, `Txt`, `Shape`, `Seg`, and so on, with `tone: pct` for a percentile colour. No colour in
   the code: classes only.
4. **Axes**: `AxisX`, `AxisY`, `Rings`.
5. **Hover**: `hover.bind(element, index)` before `.children(...)`, then a `tip(index)` returning
   `{ x, y, title, lines, pct }`. Touch works by itself: touching a mark opens the tooltip, touching elsewhere closes it.
6. **Frame**: `Chart(h, { width, height, label, ... })`. Sizes come from tokens (`tok`). Nested lists are flattened.

For a card: `body: (box) => barsSvg(h, series, noHover, box)`.

## Two-dimensional charts

- **`ScatterChart`**: two metrics on x and y, one mark per player (`mark`, `InitialMark` by default), highlighted
  players named without overlap (`placeLabels`), median lines in x and y cutting four quadrants (optional labels), an
  optional trend line (`trend`).
- **`MapChart`**: Summoner's Rift (image served from `public/map/`) in game coordinates (0 to `MAP_UNITS`, origin at
  the bottom left). Composable layers: `PointsLayer(points, { mark })` and `DensityLayer(points)` (hexagonal bins on the
  `--density-*` ramp). A layer is `{ draw, tip?, legend? }`: write your own the same way.
- **`Heatmap`**: a grid of rows by columns; `colorOf` gives the colour class of a value (`pctClass` for percentiles,
  `rampClass` for a density).

## Point cloud

- **`PointCloud`** (`web/src/ui/PointCloud.ts`): every player of a period on two metrics, drawn on a WebGL2 canvas
  (Canvas2D fallback when WebGL2 is unavailable). The inputs are typed columns: `x`, `y` (`Uint16Array`, percentiles in
  tenths, `65535` hidden), `role`, `tier`, `lp`, a visibility/emphasis `mask` (`Uint8Array`: bit 0 visible, bit 1
  emphasized for tracked players) with `maskVersion`, the `highlighted` indexes (rings), the `selected` indexes (brush),
  `colorByRole`, and the optional `names` source (`nameAt(index)`). Colors, point sizes, opacity, ring and margins come
  from the tokens (`--chart-plane-*`, `--role-*`).
- The view keeps a camera (pan by dragging, zoom by wheel or pinch around the cursor, double-click resets; the
  `Reset view` button does the same). Quadrant lines at 50 and the axes/tick labels are a light SVG overlay that
  follows the camera; the metric labels are links when `xHref` / `yHref` are given.
- Hover uses a 128 × 128 uniform grid built once per axis change (counting sort into a `Uint32Array`) to find the
  nearest visible point in O(1); the tooltip shows the Riot ID (once `names` is loaded), role, tier and LP, and the two
  percentiles. Clicking emits `Picked`; shift+drag or the `Select area` toggle emits `Brushed` with the selected
  indexes. The component draws only on demand (`requestAnimationFrame` after a change, never a loop) and updates the
  mask with `bufferSubData` when filters change.
- Events: `onPick(index)`, `onBrush(indexes)` and `onDrawn(ms)` (the draw time, for the Explore panel footer). The
  component publishes its arguments synchronously to its mounted renderer so an axis or filter change redraws in the
  same task; the canvas host exposes `data-mode`, `data-draws`, `data-data-draws`, `data-last-redraw-ms`, `data-highlighted` and
  `data-plot` for the performance and end-to-end checks.

## Text, languages and formats

**No explanatory text.** The users are scouts who know the game and the tool's domain: labels are short, and the
interface never explains what is obvious to them (no hint under a filter saying how LP work, no sentence restating what a
column shows). Text appears for a state (empty, error, nothing collected yet) or a value, not to teach.

Every displayed text comes from one typed dictionary: `web/src/i18n/lang/en/` (English, the reference), split by area
(`ui.ts`, `charts.ts`, `screens.ts`, and `maps.ts`, `kit.ts` loaded with the showcase, so absent from the production build). A component never writes text:
it calls `t("key", { param })`. Numbers and dates follow the language (`num(n, decimals)`, `date(d)` in
`i18n/index.ts`, built on `Intl`).

**Adding a language**: Pinkward ships in English only. Copy `web/src/i18n/lang/en/` to a new folder (for example
`lang/de/`), set `locale: "de-DE"` in its `index.ts` and translate the values; type each shard against its English
twin (`export const ui: Record<keyof typeof En, string> = { ... }`, with `import type { ui as En } from "../en/ui.ts"`,
and `messages` of `index.ts` as `Messages`), so that the compiler lists any missing or extra key. Nothing else to touch: every folder of `lang/` registers itself. The language
is chosen at start-up: `?lang=de-DE` in the address, else the instance's default, `DEFAULT_LANGUAGE` in `web/src/project.ts` (`en`). The names of metrics,
ratings and categories come from the API, translated in the root `i18n/` folder (see `docs/GUIDE.md`).

For a text with parameters: `"scatter.label": "{title}: {n} players"` then `t("scatter.label", { title, n })` (the
parameters are typed from the text).

## What stays on purpose

- `PercentileBar` (the HTML bar of a profile) and `PercentileCell` share `ui-ptrack` but do not go through the SVG
  primitives: they are table cells rendered by the hundred, where HTML is lighter.
- Placement ratios inside charts (approximate text width, line height, share of the width reserved for labels) are
  layout calculation constants, not style.
- Props and model schemas in the screens carry their real types (`data/schema.ts` for API shapes, `typed<A>()` in
  `ui/typed.ts` for app-side values): Effect UI never decodes them, so `type Props = typeof Props.Type` needs no cast.
  Only generic page-value props (`DataTable`, chart hovers) still use `Schema.Any`.
- The tints of the mini rank crests (`rankCrests.ts`) are the official artwork's, so they are coloured despite the
  black and white theme.
- Two module-level caches read while drawing: the tokens (`chart/token.ts`, forgotten on resize) and the pointer's last
  move over a table (`DataTable.ts`). Pure view functions cannot reach a service, and a Subscription would send a
  message for every pointer move.
