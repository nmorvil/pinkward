# Guide: make Pinkward yours

Pinkward is configured and extended with files, not code: SQL models in `transforms/`, SQL metrics in `metrics/`,
ratings in `ratings/` and the lab settings in `pinkward.toml`. The engine knows nothing about League of Legends
fields; it runs the SQL and serves the result.

The commands below assume a release build (`cargo build --release`), with the binary at `target/release/pinkward`
(or `cargo run --release -- <command>`). The first build compiles DuckDB: on a machine with less than 16 GB of
memory, limit it with `export CARGO_BUILD_JOBS=6`.

## Before you start

```sh
export RIOT_API_KEY=RGAPI-...
./target/release/pinkward check       # validate the SQL and TOML files, in milliseconds
./target/release/pinkward collect     # one collection pass (or `pinkward run` forever)
./target/release/pinkward transform   # rebuild every model, metric and rating
./target/release/pinkward serve       # API and interface on 0.0.0.0:8080
```

Environment variables (`RIOT_API_KEY`, `RIOT_API_KEY_FILE`, `PINKWARD_PASSWORD`...) are listed in
[`docs/DEPLOY.md`](DEPLOY.md#environment-variables).

`pinkward transform --watch` recomputes on every change of `transforms/`, `metrics/`, `ratings/` or
`pinkward.toml`: keep it open while editing.

## 1. Add a metric

One file in `metrics/<name>.sql` is one metric. Drop this `metrics/kda.sql`:

```sql
-- label: KDA
-- short: KDA
-- description: (Kills + assists) divided by deaths, deaths counted as 1
-- direction: higher
-- unit: pts
-- category: combat
-- featured: false
SELECT
    player_id, match_key, role,
    (kills + assists) * 1.0 / greatest(deaths, 1) AS value
FROM stg_participants
```

A match-grain metric returns one row per player and match with the columns `player_id`, `match_key`, `role` and
`value` (integer keys: use `player_id` and `match_key`, not `puuid` and `match_id`). A player-grain metric adds
`-- grain: player` and returns one row per player: `player_id`, `role`, `value`, `games`.

The header is the block of leading `-- key: value` comment lines at the top of the file. Each key is a single
word and can appear once; `check` refuses unknown or duplicate keys, wrong values, empty `label` or `short`, and
translation keys such as `label.fr` (translations go in `i18n/<lang>.toml`). A comment whose first word contains a
space (for example `-- Gold lead at 15: ...`) is prose, not a header.

| Key | Meaning |
|---|---|
| `label` | Name in the interface. Defaults to the metric's file name; cannot be empty. |
| `short` | Abbreviated label for tables and charts. Defaults to `label`; cannot be empty. |
| `description` | Text shown with the metric in the interface. Defaults to empty. |
| `direction` | `higher` (default), `lower`, or `none`. Which way is good: the percentile is inverted for `lower`; with `none` the metric has no good side (the time of the first back, champion pool size, damage taken...), its percentile is still its position in the distribution, the interface neither colours it nor ranks it as a strength or weakness, and a rating cannot weigh it. The legacy `higher_is_better` boolean is still read when `direction` is absent (`true` = higher, `false` = lower). |
| `unit` | Text written after the value. Any text is accepted; the interface formats `%`, `count`, `CS`, `CS/min`, `damage/gold`, `deaths`, `gold`, `/min`, `pts`, `pts/min`, `s` and `XP`, and writes any other unit as it is (`unit.<unit>` in `web/src/i18n/lang/*/ui.ts` translates it). Defaults to empty. |
| `category` | Required: one of the ids of `metrics/categories.toml` (`lane`, `combat`, `survival`, `objectives`, `vision`, `economy`, `profile`, `impact` as shipped). It groups metrics in the interface, in the order of that file. |
| `featured` | `true` or `false` (default `false`). Featured metrics sort first in their category's columns; the first featured metric of each category (catalog order) is the category's column in the scouting overview; featured match-grain metrics are averaged per champion for the player sheet's champion pool. |
| `grain` | `match` (default) or `player`; chooses the returned columns above. |
| `higher_is_better` | Legacy boolean (`true` or `false`), read only when `direction` is absent: `true` is `higher`, `false` is `lower`. Prefer `direction`. |

English is the base text; translations live in `i18n/<lang>.toml` (see "Translate" below).

**A category of your own**: add it to `metrics/categories.toml` (the order of the file is the order of the tabs and
sections in the interface), then use its id in `-- category:`:

```toml
[[category]]
id = "draft"
label = "Draft"
```

Validate, then compute:

```sh
./target/release/pinkward check
./target/release/pinkward transform
```

`check` prints `ok: <n> models, <n> metrics, <n> ratings in <elapsed>` and refuses unknown headers, unknown values
of `direction`, `category`, `featured`, `grain` or `higher_is_better`, a metric that does not mention its output
columns, or an unknown `getvariable()` name, with the file and line. `transform` runs the same check at the start of
every pass.

In the interface, a player's sheet lists KDA under "All the metrics" with its value and percentile, and `/api/metrics`
lists it in the catalog. The Scouting screen's `Combat` category shows up to 8 metric columns, featured ones first
(`featured: true` sorts it among the category's featured metrics); `/api/players?sort=kda` sorts by it in any case.
On the tests' fixture games, `puuid-1` (top) gets `(1 + 2) / 2 = 1.5` KDA.

Add its expected average to `tests/metrics.toml` (see "Check nothing broke" below) so a later change to the query or
the fixtures cannot alter it silently.

## 2. Tune a rating

A rating in `ratings/<name>.toml` turns percentiles into a 0-100 score. Edit the weights in
`ratings/overall.toml`, or add a file for a new rating:

```toml
label = "Focused jungle rating"
description = "Objectives and early presence in the jungle"

[weights]
wp_wpa_per_min = 3
gold_diff_15 = 2
kill_participation = 1.5
surv_deaths = 1

[weights.JUNGLE]
obj_presence = 3
kill_participation = 2
surv_deaths = 0.5
```

- Weights are numbers of 0 or more; only their ratios matter. `0` leaves a metric out for that role.
- A role's table (`TOP`, `JUNGLE`, `MIDDLE`, `BOTTOM`, `UTILITY`, any case) overrides the common weights metric by
  metric.
- A metric that does not exist, or whose `direction` is `none`, is refused by `pinkward check` and `transform`.
- `overall` is the default rating; otherwise the first by name. A weight change is applied by the next `transform`
  pass (and visible on the next page load in the interface's rating selector and columns).

```sh
./target/release/pinkward check
./target/release/pinkward transform
```

## 3. Add a model

One `.sql` file in `transforms/**/` is one table (or view) named after the file. Put shared analysis in
`transforms/profile/`, staging views of the raw tables in `transforms/staging/`. For example
`transforms/profile/prof_cs_per_min.sql`:

```sql
-- One row per player and match with the player's end-of-game creep score per minute.
-- unique_key: match_key
SELECT
    player_id, match_key, role,
    cs::DOUBLE / (duration_s / 60.0) AS cs_per_min
FROM stg_participants
```

- The file holds a single `SELECT`. Dependencies are inferred from the model names used in `FROM`/`JOIN`; do not
  qualify them (`FROM stg_participants`, never `main.stg_participants`).
- `-- unique_key: match_key` makes the model incremental (one row per game); `-- unique_key: player_id` is for
  profiles whose rows depend on all of a player's games. Leave it out for a full table.
- `-- materialized: view` makes it a view instead of a table (the rule for event- and minute-grain models; see
  `docs/ARCHITECTURE.md`).
- A fitted model uses `-- fit: logistic`, `-- target: <column>`; see the fitted models in `transforms/wp/`.
- `-- keeps: <column> in <param>` says the model keeps only the values of a `[params]` list in that column, to save
  disk: `lane_minute` keeps the minutes of `lane_minutes = [5, 10, 15]`, `lane_firsts` the levels of
  `lane_levels = [2, 6]`. A metric (or a model) that reads `minute = 20` from it, or from a view of it, is refused
  by the validator with the value to add to the list.

The validator refuses duplicate names, dependency cycles, a reserved name (`metric_values`, `riot_*`, ...), a
`unique_key` that is not in the query, and unknown headers. Then compute and query it:

```sh
./target/release/pinkward check
./target/release/pinkward transform
./target/release/pinkward sql "SELECT * FROM prof_cs_per_min LIMIT 5"
```

A metric can read it like any other model:

```sql
-- label: CS per minute
-- short: CSM
-- description: Lane and jungle CS at the end of the game, per minute
-- direction: higher
-- unit: CS/min
-- category: lane
SELECT player_id, match_key, role, cs_per_min AS value FROM prof_cs_per_min
```

## 4. Change the region or the leagues

Configuration is in `pinkward.toml`:

```toml
platform = "euw1"     # platform used for ranks and league listings (euw1, na1, kr, ...)
region = "europe"     # routing region used for accounts and matches (europe, americas, asia, sea, ...)

[collect]
queue = 420           # 420 = ranked solo
leagues = ["CHALLENGER", "GRANDMASTER", "MASTER", "DIAMOND"]
players = ["Name#TAG"]
```

- **Region**: set `platform` and `region` to the same region's pair (for example `na1` + `americas`, `kr` +
  `asia`). The collected data is tied to a server, so point `[storage] dir` to a new folder (or stop the collection
  and move the old data away) instead of mixing two regions in one database. The tracked Riot IDs are resolved on
  the new routing region.
- **Leagues**: `leagues` lists the ranked solo tiers whose players you collect. An apex tier (`CHALLENGER`,
  `GRANDMASTER`, `MASTER`) costs one request per pass; another tier (`DIAMOND`, `PLATINUM`, ...) is listed with all
  its divisions every `league_refresh_hours` (24 by default) and its players' histories are read `crawl_per_pass` at
  a time. Run `pinkward leagues` to list them now without collecting games.
- After narrowing `leagues` on existing data, stop the collection, check what would go, then remove it:

  ```sh
  ./target/release/pinkward leagues
  ./target/release/pinkward prune --dry-run
  ./target/release/pinkward prune
  ```

  `prune` refuses to run until every tier has a complete list, and keeps the games that have at least one player of
  the configured leagues. `prune` needs the collector stopped (the database is locked by the running process).

## 5. Track players

Add Riot IDs to `players` in `pinkward.toml`:

```toml
[collect]
players = ["Name#EUW", "Another#EUW"]
```

The next `collect` resolves each Riot ID to a PUUID on the routing region (a Riot ID can change, the PUUID does
not) and adds their games to the collection. They are marked `tracked` in `/api/players` and the interface filter
`tracked=true` keeps only them; their player sheet is available even before they have games in the period. Remove a
name from the list to stop tracking the player without removing the games already collected.

## 6. Change the screens

The interface is in `web/` (TypeScript, [Effect UI](https://ui.effect.website); `docs/effect-ui.md` is the short
version). Run it with `npm run dev` in `web/` against a running `pinkward serve`, or on the bundled sample data with
`?mock=1` in the address (no API needed).

**Reorder, remove or add a block of the player sheet.** The sheet is the list `PLAYER_BLOCKS` in
`web/src/screens/player.ts`: each entry is a key and a function of the sheet (`d`, the player's detail from the API;
`entries`, every metric with its value and percentile; `o`, the filters and context). Move an entry to move the
block, delete it to remove the block, or add one:

```ts
// a second metric grid, with the vision metrics only
{ key: "vision", view: ({ entries, h, o }) => AllMetrics(h, entries.filter((e) => e.m.category === "vision"), o.categories) }
```

A block is a function of plain data: anything of `web/src/ui/` fits in it (see the blocks already there, such as
`Champions` or `Form`, for loads that depend on the sheet's filters).

**Add a screen.** A screen of its own is a page: an Effect UI component in a file, plus one entry in `PAGES`
(`web/src/screens/pages.ts`) with its path, label, icon, sidebar section and a `load` that imports the component. It
appears at `#/<path>` (the `Page` route of `web/src/screens/routes.ts`), in the sidebar and in the command palette
(⌘K), and its code loads on first visit (`Component.lazy`). `web/src/examples/metricsPage.ts` is a complete page (it
loads the metric catalog through the `Api` service and lists it by category, with its error state) with the entry to
paste in its header comment. The built-in screens (the table, the sheet, the comparison, the watchlist) are
components too, wired in `web/src/screens/App.ts`; a new data shape of the API is a Schema in
`web/src/data/schema.ts`, and a new request a `resource(path, Schema)` in `web/src/data/api.ts`.

**Build with the library.** Tables, percentile bars, charts (radar, pizza, swarm, scatter, map, heatmap), share cards:
`web/src/ui/`, documented in `docs/ui.md` and shown live by `npm run dev` at `#/kit` (the showcase is not part of the production build). Every text goes through `t()` and the
dictionary in `web/src/i18n/lang/` (the compiler checks that each language has every key).

**Your source link.** The interface links to its source code, at the foot of the sidebar and of each page: set
`SOURCE_URL` in `web/src/project.ts` to your fork. The AGPL asks a modified version used over a network to offer its
source.

**Change the look.** Colours, fonts and spacing are CSS variables in `web/src/design/tokens.css` (`docs/ui.md`,
"Changing the theme").

## 7. Translate

The interface has two kinds of text, each in one place per language:

- **What the server sends** (metric, rating and category names): `i18n/<lang>.toml`, the file name being the
  language tag (`fr`, `pt-br`). Pinkward ships in English only: the folder holds a README (with an example) until you add a language.
  A missing entry falls back to the English text of the metric's header, the rating's file or
  `metrics/categories.toml`, so a language can be translated a few names at a time:

  ```toml
  [categories]
  lane = "Lane"

  [metrics.kda]
  label = "KDA"
  description = "(Kills + assistances) divisés par les morts, une mort au minimum"

  [ratings.overall]
  label = "Note Pinkward"
  ```

  `pinkward check` refuses an entry that names no metric, rating or category, and an unknown field.
- **The interface itself** (buttons, headings, formats): a folder of `web/src/i18n/lang/`, see `docs/ui.md`, "Text,
  languages and formats".

The interface is in `DEFAULT_LANGUAGE` (`web/src/project.ts`, English) unless the address asks for another language:
`?lang=<tag>`.

## 8. Check nothing broke

Run the full gate before every merge:

```sh
scripts/check-all.sh
```

It runs, in order:

1. `cargo fmt --check`;
2. `cargo clippy --all-targets -- -D warnings`;
3. `cargo test` — unit and integration tests, including the validator tests and the metric expectations on the
   fixtures;
4. `pinkward check` — the SQL/TOML validator;
5. `scripts/perf-check.sh` — the frozen performance set with its budgets (full pass, one new
   lot, nothing new, API latency); skipped when there is no set, make yours once with `scripts/perf-set.py`;
6. `npm run fmt:check` in `web/` — front end formatting (dprint);
7. `npm test` in `web/` — unit tests of the front's logic (vitest and `@effect/vitest`): the derived values, the
   addresses, the `Api` service against the mock and fake transports;
8. `npm run e2e` in `web/` — Playwright end-to-end tests of the built front on the mock (`?mock=1`): main journeys,
   console errors and horizontal overflow at 390 and 1440 px (under a minute, no API or network needed).
   `node scripts/perf.mjs <label>` after a build times the main interactions and takes screenshots, to compare two
   versions.

Tests per metric use `tests/fixtures/`: a few small fake Riot payloads (matches, timelines, league entries) built by
`tests/fixtures/generate.py`, run through the whole pipeline by `cargo test`. To pin a metric's value on them, add
an entry to `tests/metrics.toml`:

```toml
[[expect]]
metric = "kda"
player = "puuid-1"
role = "TOP"
avg = 1.5
why = "(1 kill + 2 assists) / 2 deaths"
```

`cargo test` fails with the expected and actual average if a query or a fixture changes it. After editing a model,
a metric or `pinkward.toml`, `pinkward transform` and `scripts/check-all.sh` are the same check as pushing to a fork:
if both pass, nothing else is required.
