# Pinkward: architecture

Pinkward is an open source scouting lab for League of Legends SoloQ.
`docker compose up` runs a complete instance that keeps itself up to date.
Teams and clubs can fork it and make it their own: SQL transforms, metrics and the interface.

UI library: [`docs/ui.md`](ui.md). Documentation index: [`docs/README.md`](README.md).

## Principles

- **One Rust binary**, `pinkward`, with subcommands for collection, transforms, the API, maintenance and erasure: see the [commands table](../README.md#commands).
- **No JSON is stored.** Every Riot response is flattened in Rust as it is collected, then written as zstd Parquet, one flat table per lot. Everything can be recomputed from these tables without calling the API again.
- **Transforms are SQL files run by DuckDB.** The Rust code knows nothing about what Riot's fields mean: it collects, flattens, stores, then runs the SQL.
- **A single process writes to DuckDB.** Collection, transforms and the API run in the same process.
- **Nothing is tied to a region**: the platform (`euw1`) and the routing region (`europe`) come from the configuration.

## Layout

```
src/                    Rust binary
transforms/             one .sql file = one table (a single SELECT)
metrics/                one .sql file = one metric, with a header
ratings/                one .toml file = one rating (weights of metrics)
pinkward.toml           configuration (regions, players, pace, SQL params)
data/                   (volume, ignored by git)
  riot/<table>/date=YYYY-MM-DD/lot-<timestamp>.parquet
  pinkward.duckdb       collection state and computed tables
web/                    Effect UI front end (see docs/effect-ui.md)
  src/main.ts           mounts the app with the router, the API layer (server or ?mock=1) and the storage
  src/screens/          the shell (App.ts), the routes, one component per screen
  src/data/             the API's Schemas, its requests and their cache, the watchlist
  src/ui/               the component library (docs/ui.md)
```

## Collection (`collect`)

1. The players come from two sources, and only from them: the tracked players (`players`), resolved from Riot ID to PUUID with account-v1 on the routing region (a Riot ID can change, so everything is keyed by PUUID), and the ranked solo leagues of `leagues` (see "Leagues" below). Since a game is only found in the history of one of these players, every game collected has at least one of them.
2. For each player: their rank (league-v4 by-puuid for a tracked player; a league player's rank comes with the list), then their match ids (match-v5, queue `queue`, over `history_days` the first time, then since the last complete pass minus an hour).
3. For each unknown match: the match and its timeline. Up to `concurrency` requests are in flight; the rate limiter sets the pace.
4. Each response is flattened in Rust as soon as it arrives (see "Flat raw tables") and never written as JSON. Every `lot_size` matches, the lot is written as zstd Parquet, one file per table. Files are written aside (`.tmp`) and renamed together; `_state_matches` is updated only after the renames, so a crash in between makes those matches be collected again, with no loss. The DuckDB lock is only taken for that last update.
5. The rate limiter follows Riot's headers (`X-App-Rate-Limit`, `X-Method-Rate-Limit` and their `-Count`), never hard-coded values. `max_share` leaves part of the key's budget to other uses. A 429 pauses every request on the bucket for `Retry-After`.

Collection state (players, matches already collected, league lists) lives in `_state_*` tables of `pinkward.duckdb`. The
collector's database calls run on the blocking pool: the writer lock is shared with transform passes, which can hold it
for minutes, and waiting on it from a tokio worker would stall the API served by the same process.

**Disk space.** Below `[storage] min_free_gb` (10 by default, 0 turns it off) of free space on the file system of the raw lots (`storage.dir/riot`, which may be mounted on another disk), a collection pass does not start, and one in progress stops after its current lot. Nothing is deleted: the transforms and the API go on, and the collection resumes at the first pass that finds the space again. `/api/health` reports the pause.

**A refused key.** A 401 or 403 from Riot means the key is invalid or expired: the pass stops at once (every other request would be refused too) and `/api/health` reports it until a pass succeeds.

### Leagues

`[collect] leagues = ["CHALLENGER", "GRANDMASTER", "MASTER", "DIAMOND"]` lists ranked solo tiers (league-v4, on the platform):

- An **apex** tier (`CHALLENGER`, `GRANDMASTER`, `MASTER`) is one request (`/challengerleagues/by-queue/...`). It is listed at every pass, and the match ids of all its players are read at every pass.
- **Any other tier** is listed with all its divisions (`/entries/RANKED_SOLO_5x5/DIAMOND/I?page=n`, 205 players per page, until an empty page), every `league_refresh_hours` (24 by default), or by `pinkward leagues`. Its players' match ids are read `crawl_per_pass` at a time: never read first (the most often met in the collected games first), then the longest since read. `_state_league_players` holds the latest complete list of each tier.
- Every entry becomes a `riot_league` row, shaped like a by-puuid answer (`tier`, `rank`, `leaguePoints`...). The rows of a listing are written as a lot of their own before `_state_leagues(tier, listed_at, players, requests)` records the list as complete.
- Measured on EUW (2026-12-14): DIAMOND is 158,767 players, listed in 780 requests (776 pages and one empty page per division) in 3 minutes, the method limit of the endpoint setting the pace. CHALLENGER, GRANDMASTER and MASTER are 300, 700 and 10,000 players (one request each). With `crawl_per_pass = 2000`, every Diamond history is read once in about 80 passes; the first time, over `history_days`.
- `players` holds every league player, with or without games (171,000 with Diamond); the API lists only the players with games in the period (`player_period`), so the Diamond players without games only show through their own sheet.

`pinkward leagues` lists every configured tier now, whatever the date of the last list, without collecting games.

### Pruning (`prune`)

`pinkward prune [--dry-run] [--older-than-days N]` removes from the flat tables keyed by match (`riot_matches`, `riot_participants`, `riot_teams`, `riot_frames`, `riot_events`, `riot_kill_damage`) every game where no participant has a ranked solo entry of one of `leagues` in `riot_league`, at any date. `riot_league`, `riot_accounts` and `riot_items` are not touched. `--dry-run` prints the number of games and the space they take (estimated in proportion to the rows of each file), and changes nothing.

- **Retention**: `--older-than-days N` removes the games started more than N days ago instead (`gameStartTimestamp`), with no look at the leagues. `[storage] retention_days` (0, off, by default) makes `run` and `collect --watch` do it before a pass, once the oldest game is 7 days past it (`RETENTION_SLACK_DAYS`): each prune makes the next transform rebuild the models, so about once a week. The partitions `date=` are the day a lot was collected, not the day of its games, hence a prune by game rather than deleting folders.
- **Guard** (leagues only): it refuses to run unless every tier of `leagues` has a complete list recorded in `_state_leagues` and rows in `riot_league` (run `pinkward leagues` first). Without that, the games of the players of a tier never listed would all go: the crawl alone left a few Diamond rows, not the whole league.
- It needs the collection stopped: the database is locked by the process that uses it, so `prune` cannot open it next to a running collector.
- The pruned ids are written to `_state_pruned` first, then each file holding some of them is rewritten aside (`.parquet.tmp`, same name, same row order, same arrival number) and renamed over the old one, or deleted when nothing is left; the participants go last. An interrupted run is finished by the next one. The games stay in `_state_matches`, so they are never fetched again.
- The models stay consistent: every model but the fits is rebuilt from every lot by the next `transform` (a model keyed by player holds aggregates of the removed games that no game key can delete, and a prune is rare); the generations move, so the metrics are computed again; a fit keeps its coefficients until it is refitted.
- Measured on the collection of 2026-12-14 (697,841 games): with `leagues` down to DIAMOND, 7,854 games (1.1 %) have no Diamond+ player and the dry run counts 0.32 GB in 709 files per table, in 75 s (5.8 GB of memory); down to MASTER only, it would be 258,019 games (37 %) and 10.3 GB. Games by number of Diamond+ players: 0: 7,854; 1: 19,755; 2: 20,423; 3: 23,695; 4: 31,465; 5 to 10: 589,248. On a copy of 300 lots (30,000 games, 1,880 pruned): 768 files rewritten in 100 s, 102 MB freed (the estimate said 80: DuckDB's writer compresses better than the collector's), then a `transform` of 25 s instead of 110 s for a full one.

## Flat raw tables

There is no hand-written column list: the flattener walks the `serde_json::Value` and every leaf field becomes a column named after its path joined with `_` (`challenges_kda`, `damageStats_totalDamageDone`, `position_x`). A field Riot adds later becomes a new column. Only the seeds (columns that exist before the first lot, so that SQL works on an empty lab) are written by hand, in `src/flatten/defs.rs`.

| Table | One row per | Columns |
|---|---|---|
| `riot_matches` | match | 16 |
| `riot_participants` | player and match | 313 |
| `riot_teams` | team and match | 21 |
| `riot_frames` | player and minute | 51 |
| `riot_events` | timeline event (`minute`, `event_index`) | 39 |
| `riot_kill_damage` | damage source of a kill (`direction`: `victimDamageReceived`…) | 14 |
| `riot_league` | rank entry, at every collection (history) | 13 |
| `riot_accounts` | account | 5 |

Rules:
- Column names are case-insensitive in DuckDB: on a collision, `_2` is appended (`riotIdTagLine_2`).
- Types are inferred **per lot**: integer → `BIGINT`, integers mixed with decimals → `DOUBLE`, `BOOLEAN`, string → `VARCHAR`, list of scalars → typed list (`BIGINT[]` for `assistingParticipantIds`), list of objects → `VARCHAR` holding JSON, always null → `VARCHAR`. A column mixing strings and other types becomes `VARCHAR`.
- The schema may change from one lot to the next: tables are read with `union_by_name` (tested with `BIGINT` in one lot and `DOUBLE` in another).
- Each match has a unique `match_id` and a known match is never collected again, so there is no deduplication on read. `riot_league` is a history (one row per rank entry and per collection, with `collected_at`).
- Writing uses the `arrow` and `parquet` crates (the arrow version already built by `duckdb`), zstd level 3, one file per table and per lot. Frames and participants (mostly increasing numbers) are written without dictionary encoding; events and kill damage (many repeated values) with it.

`pinkward compact [--lots-per-file 50]` merges each run of 50 consecutive lots of a flat table into one file (`lot-<first>+<last>.parquet`, same columns, same row order) and moves the state of the incremental models to it, so nothing is computed again. It only merges lots every incremental model has already computed, and a crash is repaired by the next call. `run` and `collect --watch` call it after each pass once `[storage] compact_lots` (50, 0 turns it off) lots are ready; the command by hand is for a data directory kept offline, and needs the collection stopped (it holds the database). Fewer, bigger files make opening the `riot_*` views 30 times faster and save 12 % of the disk. A lab that only collects is compacted too (the first transform rebuilds every model in chunks, a merged file weighing its lots). The rows of a merged file follow the table's `cluster` order (`src/flatten/defs.rs`): events by `type` (then match and time), kill damage by `direction`, so the zone maps of a row group skip the types a model does not read (`stg_objectives` 2.2 → 0.7 s per 100,000 games, `stg_kills` 2.8 → 1.2 s; events take 11 % less disk, kill damage 20 % more).


## Integer keys

Riot names a player by a 78-character `puuid` and a match by a string (`EUW1_7612345678`). The flat tables keep them, but every model joins, groups, windows and sorts on integers derived from them, with no table to keep in step (`src/keys.rs`):

| Key | Derived by | |
|---|---|---|
| `match_key BIGINT` | `pw_match_key(match_id)` | the platform (up to 4 characters of `0-9A-Z`, base 44) in the high bits, the number in the low 41: reversible (`pw_match_id(match_key)`), ordered like the number within a platform. A match id of another shape stops the pass with an error. |
| `player_id BIGINT` | `pw_player_id(puuid)` | the low 63 bits of the MD5 of the puuid: the same in every pass and every lab, whatever order players come in (two players of a million share one with a probability of 1 in 10^7). |

- The macros are stored in the database, so any SQL (models, metrics, `pinkward sql`, the API) can call them.
- `stg_matches` adds `match_key` and keeps `match_id`; `stg_participants` adds `match_key` and `player_id` and keeps `puuid` and `match_id`; `players`, `stg_league` and `player_games` keep `puuid` next to `player_id`. These strings are there to join the flat tables (`riot_*`, which only have the strings) and to show; nothing else carries them.
- **For a model or a metric, the rule is a substitution**: `puuid` → `player_id` (`killer_puuid` → `killer_player_id`...) and `match_id` → `match_key`, everywhere but where a flat table `riot_*` is read. A model reading a flat table gets the integers by joining `stg_matches` or `stg_participants` on the string (as `stg_events` and `stg_frames` do), which costs no more than the join on the string it already made.
- The API keeps its contract: URLs and answers name players by `puuid` and games by `match_id`; the puuid of a request is translated once (`pw_player_id`).
- Measured on the 15,000 games of `perf-check` (2026-12-14), against the same models on strings: `fight_player_game` 2.0 → 1.1 s, `prof_first_back` 3.0 → 1.4 s, `lane_firsts` 1.15 → 0.85 s, `metric_player` 1.0 → 0.7 s; `perf-check`: a full pass 65 → 40 s, a lot of 100 games 13.2 → 10.7 s, the database 783 → 732 MB.

## Transforms (`transform`)

**Rule: a model at the grain of the event or of the minute is a view** (`-- materialized: view`): it costs nothing to write and is computed, filtered, by whatever reads it. Only models at the grain of a player in a match, or coarser, are tables. Exception, justified by a comment in the file: a fine-grained table read by several models or by metrics, when the measurement shows it must be written.

- Each `transforms/**/<name>.sql` file holds one `SELECT` and produces the table `<name>`. File names are unique across the folder.
- Dependencies are read from the SQL: using another file's name as a table (`FROM`, `JOIN`) creates a dependency; a column, an alias or a CTE of the same name does not. Write model names unqualified. The binary sorts the files and runs them in order.
- Each flat table is a temporary view `riot_*` over its Parquet files (`read_parquet(..., union_by_name = true)`). Missing columns read as NULL. The seed columns always exist, even with no file at all. A view is bound to the lots a model reads when the model runs (the new lots only, for an incremental model); after the models, only the tables the metrics read (directly or through views) are bound to every lot again. Binding every table to every lot at the end of a pass cost 45 s on 10,000 lots per table, for nothing.
- The rows of each lot, read from its Parquet footer for a fit that waits for its data to grow (`refit_growth`), are kept in `_state_lot_rows` (keyed by the lot, its size and time): a process that had not read them read 10,000 footers per table at every pass.
- **Complete models** (no header) are rebuilt when their SQL, the params, the lots of the flat tables they read, or something upstream changed. A pass with nothing new rebuilds nothing.
- **Views**: `-- materialized: view` makes the model a temporary view of the session, not a table. The models that read it get its filters pushed down to the Parquet files (`stg_events` is a view: `stg_kills` only reads the `CHAMPION_KILL` events, and the 26 million rows of the table never exist). A view cannot be incremental or fitted, and it is not saved in the database file: only models read by the interface must be tables.
- **Arrival number** (`[storage] arrival`, on by default): every incremental table carries `_arrival`, the timestamp of the lot a row came in, and is written in that order, never by sorting the whole table. A full rebuild is made like a series of passes, 1,000 lots (about 100,000 games) at a time in arrival order (`FULL_CHUNK_LOTS`), each chunk appended straight from its query: one query over every game held them all in memory and slowed down faster than the games grew, until it ran out of memory at 1,000,000 games. In chunks, the memory a model needs no longer grows with the games (the 100,000 games of the measure below, cut in 4 chunks, give the same tables in no more time). While a chunk runs, the tables upstream show the rows of its lots (`_arrival BETWEEN` the first and last of them: a range of the table). While an incremental model runs, the tables upstream are filtered on `_arrival IN (new lots)` instead of `match_id IN (…)`: the new rows are at the end of the table and the zone maps skip the rest, where a key filter reads every row group (ids do not follow the order of arrival). The models read the tables through a view without the column. The `DELETE` of the keys that come back is skipped when `_state_matches` shows the keys were first collected in the lots being read. A rebuild in a single chunk reads the tables upstream without any filter: a list of every arrival number kept every row anyway, and made the plans several times slower and hungrier as the lots grew (`fight_player_phase`: 36 s and out of memory with 4 GB, against 5 s, on 100,000 games).
- The arrival number of a row is looked up with a scalar subquery on `_arr_<key>`, not a LEFT JOIN: the tables written earlier in the pass (in its transaction) have no statistics, the model's rows were estimated at a few, and the join was turned around to build its hash table on them (half of a chunk of `lane_firsts`).
- `PINKWARD_TRACE=1` (or `RUST_LOG=pinkward=debug`) logs at debug level, for each incremental model, the time of its steps (views and keys, compute, delete, insert) and the memory DuckDB holds, and the time since the start of the process at the steps of the pass (`+<ms>`).
- **A pass is one transaction**: models, metrics and ratings are committed together (the API sees a pass at once, and a failure rolls the whole pass back: the next one starts again from the last that succeeded). The state of the models (`_state_models`, `_state_lots`, `_state_gen`) is read once when the pass starts and written once when its models are done. The fingerprints kept in the state are SipHash-1-3 hashes with fixed keys (`src/hash.rs`), so they survive a toolchain update. The pass ends with a checkpoint, so that the WAL does not grow from pass to pass.
- **Models keyed by player**: `-- unique_key: player_id` is for a model whose rows of a player depend on all the player's games (sessions, champion pool, main role, `prof_games`): a pass computes again, from all their rows, the players found in the new lots, deletes their rows and appends the new ones. While it runs, the flat tables show every lot and the incremental tables it reads show the rows of those players. The players it computed again are kept in `_state_moved_player_id` until the metrics stage has read them. A model keyed by game that reads a model keyed by player is rebuilt when that one changes (its rows are not those of the new lots).
- **Incremental models**: `-- unique_key: match_key` computes only the rows of the lots the model has not seen, deletes the rows whose key comes back, and appends the new ones. The rule is transitive:
  - while an incremental model runs, the flat tables show only the new lots, and **the incremental tables it reads (directly or through views) show only the rows of the new keys**. The keys are the `unique_key` values found in the new lots. So a model "per game" (a row depends only on its game) becomes incremental with one header line, however deep it sits.
  - the model is rebuilt from every lot when its SQL, the SQL of a view it reads, or a param they read (`getvariable`) changes, or when something it reads and that is not incremental changed. Such a model (an aggregate over every game, a fit) is read in full: if it changes at every pass, the incremental models reading it are rebuilt at every pass, so **do not key by game a model whose rows depend on other games** (profiles, sessions, pools): key it by player (see "Models keyed by player"). The engine rebuilds a complete model that an incremental one reads, compares the result with the previous table, and does not move the models downstream when nothing changed (`rebuilt, unchanged`, as for `towers`).
  - `unique_key` must be a column of the flat tables the model reads, or a key derived from one (`match_key` from `match_id`, `player_id` from `puuid`: the engine computes it on the distinct values of the new lots). It is `match_key` for the models per game of the project, `player_id` for the profile models per player.
- **Fitted models**: a model headed `-- fit: logistic` + `-- target: <column>` is not a table of its SELECT's rows: the SELECT is the training set (one row per observation, the 0/1 target and numeric variables), the engine fits a ridge logistic regression (Newton/IRLS, written in `src/fit.rs`) and writes `<name>(feature, coefficient)` (with an `intercept` row, original scale of the variables) and `<name>_quality(split, n, positives, log_loss, brier, auc)`. Optional headers: `-- keys: a, b` (identifier columns that are not variables), `-- l2: 1.0` (ridge strength on standardized variables), `-- max_rows: 4000000` (fit on a deterministic sample when the SELECT returns more rows: the training set is held in memory. The sample is made of whole groups of the first key, `match_key`: the incremental tables keyed by it are masked to the keys whose hash falls under a threshold, so only those games are computed; a pilot of 5,000 games gives the rows per game. A sample of rows computed the whole training set twice, 300 s at 1,000,000 games), `-- refit_growth: 0.25` (keep the last fit until the SELECT has 25 % more rows than when it was fitted: an incremental model that reads the fit, like `wp_events`, then only computes its new games, and is rebuilt when the model is refitted). A column named `holdout` (0/1) keeps its rows out of the fit and gives the `valid` row of the quality table; hold out whole groups (e.g. matches) to avoid leakage. The training set is read as Arrow batches, and each Newton step sums its rows in 64 fixed blocks computed on every core and added in block order, so the coefficients do not depend on the number of threads (`wp_model` on 4 M rows: 15 s → 7 s, of which 5 s are its SELECT; the coefficients moved by 2e-7 against the single-threaded sum, the convergence tolerance being 1e-8 on the standardized ones: no percentile or rating changed). Every other column is a variable, so adding one to the SELECT needs no Rust change. Another model applies the coefficients in SQL (a join on `feature`), and the dependency order works as for any model: citing `<name>` makes it a dependency.
- **Memory**: `storage.memory_limit` (4 GB by default). Beyond it, DuckDB spills to `data/tmp` instead of failing.
- **Threads**: `-- threads: 4` caps the threads for a model that would not fit in memory.
- `[params]` in `pinkward.toml` become DuckDB variables, read with `getvariable('fight_gap_s')`; a list
  (`lane_minutes = [5, 10, 15]`) becomes a DuckDB list (`list_contains(getvariable('lane_minutes'), minute)`). A
  model or a metric is computed again when a param its SQL (or a view it reads) names changes, not any param: tuning
  `wp_open_min` recomputes the two win-probability tables and metrics that read it, not every model.
- **Only what is read is kept.** At a million games a table of every event or every minute weighs gigabytes: the
  staging tables keep the columns and events something reads (`stg_wards` only the real wards), `wp_credit` (one row
  per kill and player) is a view summed per player and game by `wp_player_game`, and `lane_minute` and `lane_firsts`
  keep the minutes and levels of `[params]` lists (`-- keeps:`, checked by the validator). Measured on 1.16 million
  games: the DuckDB database file 59 → 40 GB (33 GB of data).
- `transform --watch` recomputes on every save.

## Metrics (`metrics/`)

One file per metric, `metrics/<name>.sql`: one row per player and match with `player_id`, `match_key`, `role`, `value` (see "Integer keys"), or, with `-- grain: player`, one row per player with `player_id`, `role`, `value`, `games`. The header keys (`label`, `short`, `description`, `direction`, `unit`, `category`, `featured`, `grain`), the columns each grain returns and the checks made by `check` are specified in [`docs/GUIDE.md`](GUIDE.md#1-add-a-metric).

- Translations are not in the metric file: `i18n/<lang>.toml` (`[metrics.<name>]`: `label`, `short`, `description`) holds each language's texts for every metric, rating (`[ratings.<name>]`) and category (`[categories]`), the file name being the language tag (`fr`, `pt-br`...). Adding a language is adding a file. Every missing text falls back to the English one (a translated `label` stands in for `short` when the metric has no `short` of its own). The lines naming a metric are not part of what it computes, so fixing a text computes no metric again.
- Player-grain metrics have no date per game: they exist for the longest period only (see below).

Computations shared by several metrics belong in models of `transforms/profile/` (`prof_games`, `prof_sessions`, `prof_team_lead`...), and every threshold in `[params]`, read with `getvariable()`.

Item prices and recipes come from Data Dragon: each `collect` fetches the latest version's `item.json` when the version changed (`pinkward items` does only that) and flattens it to `riot_items`.

### Periods and precomputed percentiles

`[params] periods_days = "7,14,30"` lists the windows, in days, relative to the moment of the transform (a pass recomputes them, so they slide). The longest one has no lower bound: it is the whole collected history (`history_days`). (A string, a format kept from when params could not be lists.)

After the transforms, `metrics::build` writes, for every period:

| Table | Content |
|---|---|
| `metric_catalog` | `metric, label, short, description, direction, unit, category, grain, featured` |
| `metric_i18n` | `metric, lang, label, short, description`: the translations of `i18n/<lang>.toml`, completed with the default texts |
| `category_catalog`, `category_i18n` | `category, label, position` and `category, lang, label`: `metrics/categories.toml` and its translations |
| `player_games` | one row per player and game (`player_id, match_key, puuid, match_id, team_id, game_start, champion_id, champion_name, role, win, kills, deaths, assists, riot_id`), sorted by player; the new games are appended (a game never changes once collected) |
| `metric_values` | every metric at match grain, for every player of every collected match |
| `metric_player` | `metric, player_id, role, period_days, games, avg_value, stddev, score`: for every player of every collected game and every role played in the period; `score` is the average oriented by `direction` |
| `player_percentiles` | `player_id, role, period_days, tenths`: the percentiles of the players of `players`, in tenths of a point, in the order of the catalog sorted by metric (NULL: no percentile) |
| `metric_reference` | the distribution each percentile is read in: `metric, role, period_days, score, below, equal, total, grp` (`grp` numbers the groups in the order of the table) |
| `player_champion_games` | `player_id, role, champion, period_days, games`: the games of the players of `players` per role and champion |
| `player_champion_metric` | `metric, player_id, role, champion, period_days, games, avg_value`: the averages per champion (at least `rating_min_games` games) of the `featured` match metrics and of the metrics a rating weighs |
| `player_champion_percentiles` | `player_id, role, period_days, champion, games, metric, percentile`: the percentiles of those averages for the featured metrics (the player sheet's champion pool), written by the ratings stage |
| `player_list` | `period_days, player_id, puuid, riot_id, main_role, tier, rank, league_points, games, winrate, tracked, tenths, ratings`: one row per player and period, the percentiles (`tenths`) and the scores of every rating (`ratings`, in the order of their names) of the main role; the API's list of players is a scan of it, written in full by the ratings stage at every ranking and only for the players whose averages moved at the passes in between |
| `player_period` | `player_id, period_days, games, winrate, main_role` (players with games in the period only) |
| `metric_periods` | the periods |

The reference of a (metric, role, period) is made of every player (not only `players`) with at least `percentile_min_games` games in that role and period. A player with fewer games than that in the role and period gets no percentile (NULL in `player_percentiles`, and in the API), so nobody is ranked first on one or two games. A player's average is ranked in it: the percentile is the share of the reference below it, plus half of the ties. `score` is the average, negated for `direction: lower`, and rounded to 9 decimals: the last bits of an average follow the order its values were summed in (threads, the order rows were written), and without the rounding two players with the same average were tied in one pass and not in the next (on `perf-check`, 0.6 % of the percentiles moved by up to 4 points between two passes over the same games; the rounding ties 2,300 more scores than before, and moves 1.2 % of the percentiles, by up to 12 points, the same way at every pass). A rating's raw score and coverage are rounded the same way. `metric_reference` holds the distinct scores, with the number of reference players strictly `below` and `equal`, and the group's `total`; one extra row per group has `score = -infinity` (`below = equal = 0`) so that an ASOF join always finds the `total`. Ranking is therefore a sorted lookup, and the API ranks any average the same way, on the fly (`ASOF JOIN` on `metric_reference`). A player is ranked only with enough games, so every percentile of a pass is the rank of a reference row: the reference rows are ranked once, by window functions (`rank`, `cume_dist`) over integer group numbers, and both the reference and the percentiles come from that ranking (at 1,000,000 games: 10 s, against 29 s for a window over the distinct scores, then an ASOF join of every percentile on the names of the groups). The ratings' ASOF joins use `grp`, an integer, three times faster than the three names.

`metric_player.stddev` is the standard deviation of a player's per-game values (regularity); NULL for player-grain metrics.

**What a pass computes again.** The averages of a player only move with their games: unless a metric, a param or the catalog changed, a pass computes again (deletes, then appends sorted by player) the rows of `metric_player` and `player_period` of the players of the new games, of the players a model keyed by player computed again, and of the players with a game that left one of the shorter periods since the last pass. The averages per champion (`player_champion_metric`, `player_champion_games`) follow the same players.

The percentiles move for everybody whenever the reference does, and a ranking reads every player: `metric_reference`, `player_percentiles`, `player_champion_percentiles`, `player_rating` and `player_list` are computed again at most once every `[params] rank_interval_minutes` (60 in `pinkward.toml`; 0 or absent ranks at every pass), from the averages (they are not stored in `metric_player` for that reason): that work grows with the players and the metrics, not with the games. A pass in between still computes what depends only on the players' games and keeps the last ranking. The pass also ranks when what the ranking depends on changed: the first pass, a full pass or a metric, param or catalog change, a change of the list of champion metrics, rating files or a param read by the ratings, a ranked table that is missing, or the interval elapsed even with nothing new (the averages of the passes since the last ranking wait for the next one, recorded in `_state_metrics` as `rank_now` against `agg_now`); a ranking writes `metric_reference`, stores `rank_now` and records a `ranking` run in `_run_stats`. The interval is measured with the same `PINKWARD_NOW` moment as the periods.

**Between two rankings.** The tables of the last ranking (`metric_reference`, `player_percentiles`, `player_champion_percentiles`, `player_rating`) do not move, but the games and averages of the players do: the list of players (`player_list`) rewrites the rows of the players whose averages were computed again (their games, win rate, main role, rank and LP as of the pass, with the percentiles and ratings of the last ranking), the player sheet ranks the current averages against the reference of the last ranking, and the routes that rank on the fly (`ASOF JOIN` on `metric_reference`, champion filter) keep working against that same reference. A player's percentiles and ratings therefore lag behind their latest games until the next ranking, while their games, averages and rank are current; `/api/health` reports `transform.last_ranked_at`. The moment the periods end is the same for the metrics and the ratings of a pass (`pw_now`); `PINKWARD_NOW=<epoch µs>` sets it by hand, to compare two passes run at different times. The games new to the stage are those of `stg_participants` missing from `_metric_done`, which each pass extends (rebuilding it from every game cost a scan of the games per pass); the arrival numbers of the new games are read once, from `stg_participants`, and mask every table keyed by game (a game's rows carry the arrival number of its lot in every table).

**Sorted runs.** The tables read one player at a time (`metric_values`, `metric_player`, `player_champion_metric`, `player_champion_games`) are written as sorted runs, numbered in `_run`: a pass appends its rows sorted by player as a new run, then the two newest runs are merged (their rows written again, sorted, as one new run) while the older one is less than 4 times as large (`RUN_RATIO`). The runs grow geometrically: a player's lookup reads one row group per run (about ten at 1,000,000 games), a row is written again a few times in its life, and a pass costs in proportion to its own rows. Sorting the whole table again every 12 passes cost 90 to 150 s at 1,000,000 games, whatever the lot. A table of an earlier version gets `_run` (one run) before the pass, in a transaction of its own (adding the column inside the pass ran out of memory). **At scale**, nothing is computed or sorted in one query over every game:
- a match-grain metric computed from scratch whose tables are all keyed by game is computed 100,000 games at a time (`METRIC_CHUNK_GAMES`), in arrival order, its tables showing the rows of those games (`_arrival BETWEEN`), as a pass on new games does (one query ran out of memory at 1,000,000 games);
- `metric_player` from scratch, and every sorted write of the tables in runs (the insert of a large batch, the merge of two large runs), work on 15 million rows at a time (`PLAYER_CHUNK_ROWS`): a range of `player_id` (a hash, so the ranges are even) in sort order, the zone maps of the sorted table skipping the others. One grouping of every row ran out of memory at 100,000 games, and one sort spills the whole table, uncompressed, to the temporary directory;
- a batch of metrics computed in full larger than that is a table of the database (compressed), not a temporary one; each metric's rows of a chunk are written to it sorted by player, so each range of players written to `metric_values` reads a slice of the batch (every range read all of it: 41 scans of 611 million rows, 350 s at 1,000,000 games).

The engine gathers every metric into `metric_values`, for **every player of every collected match** (all 10 per match, not only tracked players), so the reference is a real population: with Diamond+ it holds thousands of players per role, where 1,478 Challenger matches gave 60 to 75.

## Ratings (`ratings/`)

A rating turns a player's percentiles into one 0-100 number that a team can tune. One file per rating, `ratings/<name>.toml`, read after the metrics:

```toml
label = "Pinkward rating"
description = "Weighted mean of the role's key percentiles"

[weights]                # for every role
gold_diff_15 = 2
kill_participation = 1
wp_wpa_per_min = 2
surv_deaths = 1

[weights.JUNGLE]         # a role's own table overrides the common weights, metric by metric
obj_presence = 2
kill_participation = 0   # 0 = left out for that role
```

- The texts in other languages are in `i18n/<lang>.toml` (`[ratings.<name>]`: `label`, `description`); a missing key falls back to the default text.
- A weight is a number of 0 or more; only ratios matter. A metric that does not exist, or whose `direction` is `none` (no good side: it cannot be oriented), is refused when the file is read, with the file name. So is a file with only 0 weights or unknown keys. Role names are upper-cased; a role the data does not have is never used.
- `ratings/overall.toml` is the default rating (the API picks it when it has to choose one, else the first by name); `ratings/laning.toml` shows a second one. Both explain their choices in comments.
- The files are read at every `transform` pass (`transform --watch` also watches `ratings/`), and the table is rebuilt whenever the players were ranked again or the rating files or the params changed (a change of the ratings signature forces a ranking): an edited weight is applied by the next pass. At a pass in between rankings, only the rows of `player_list` of the players whose averages moved are written, with the ratings of the last ranking.

**Computation** (`src/ratings.rs`, nothing in it knows what a metric or a role means). For every period of `periods_days`, every player of `players` and every role played:

1. The player's percentile of each weighted metric in that role comes from `player_percentiles` (player-grain metrics: the longest period, as everywhere). Percentiles are already oriented by `direction`: higher is always better.
2. `raw = sum(weight * percentile) / sum(weight)` over the metrics the player has a value for. A missing metric (not enough games, not played) leaves the mean and the remaining weights are renormalised. With less than half of the role's total weight available, there is no rating. `coverage` is the share of the weight that was available.
3. `score = (n * raw + k * 50) / (n + k)`, with `n` the number of games of the player in that role and period and `k` = `[params] rating_shrink_games` (default 5). Few games pull the score towards 50, so a lucky 3 games do not top the table.
4. Per champion, the same on the player's games on it: the average of each metric on that champion (`player_champion_metric`, kept by the metrics stage for the players whose games moved: averaging every player's games at every pass cost as much as reading `metric_values`) is ranked in the role's `metric_reference` of the period, the same way the API's champion filter does, then weighted as above. A champion needs `[params] rating_min_games` games (default 3), and so does a role rating; since a role's percentiles need `percentile_min_games` games, a role rating needs at least that many. Player-grain metrics cannot be sliced by champion: they are left out, and `coverage` of a champion rating is relative to the match-grain weights only.

Tables:

| Table | Content |
|---|---|
| `rating_catalog` | `rating, label, description` |
| `rating_i18n` | `rating, lang, label, description` |
| `rating_weights` | `rating, role, metric, weight`: the file as read (`role` NULL = common weights; a role row is complete, common weights included) |
| `rating_settings` | `min_games, shrink_games`: the two params, for processes that do not read `pinkward.toml` |
| `player_rating` | `rating, player_id, role, champion, period_days, games, score, raw_score, coverage`: `champion` NULL = all champions of the role; `games` is what `n` was; sorted by player so that a player's lookup is cheap |

The whole computation is set-based: the games of every player are grouped once per (player, role, champion) for all periods at once, ranked with one `ASOF JOIN` on `metric_reference` and weighted with one join; there is no loop per player.

## API (`serve`)

Responses carry `Server-Timing` (each SQL query and the total) and an `ETag` that holds until the writer commits a change: a matching `If-None-Match` gets a 304 with no query. The data version behind the ETag and the answer cache moves when the models change: once when a transform pass commits (not on reads, a rolled-back pass, or the collector's own `_state_*` bookkeeping), so the cache holds between passes while the collection runs. The server reads through a pool of connections separate from the writer's, so a transform pass does not hold up the API. An unknown query parameter bypasses the response cache (`&cold=1`, used by `perf-check`). `pinkward sql "EXPLAIN ANALYZE …"` runs a query on the database, to profile one. The API's connections set `asof_loop_join_threshold = 0`: ranking a few averages in a reference (`ASOF JOIN`) is then a sorted lookup, not the nested loop over every pair DuckDB picks for a small join (the player sheet's champions: 46 → 31 ms).

JSON and binary (the player plane below), served by axum. Responses are compressed (gzip, zstd and brotli, according
to `Accept-Encoding`); the response cache stores the body with its content type and keeps working with `ETag`/304.
The built front end (`web/dist`) is served by the same binary. Every route that depends on time accepts `period`
(days, one of `metric_periods`; default the longest). An unknown value, sort, direction or number answers
`400 {"error": ...}`. Nothing is computed per request except the slice of one player on one champion.

### `GET /api/health`

The state of the process, for a container health check or a glance (never cached). `ok` is `false` when `problems` is not empty.

```json
{
  "ok": true,
  "problems": [],
  "version": "0.1.0",
  "started_at": "2026-12-15T08:00:00Z",
  "collect": { "last_ok_at": "…", "last_ok_secs": 312, "running_since": null, "last_error": null, "last_error_at": null,
               "last_new_matches": 1840, "key_refused": false, "paused_for_disk": false },
  "transform": { "last_ok_at": "…", "last_ok_secs": 41, "running_since": null, "last_error": null, "last_error_at": null,
                 "last_ranked_at": "…" },
  "disk": { "free_gb": 96.4, "min_free_gb": 10 },
  "riot_key": { "state": "valid", "since": "2026-12-15T08:00:00Z" }
}
```

- `problems`: any of `riot_key_refused`, `collection_paused_low_disk`, `last_collection_failed`, `last_transform_failed`. An error stays until a pass of the same kind succeeds.
- `version`: the binary's version (`CARGO_PKG_VERSION`).
- In demo mode (`pinkward demo`), `/api/health` answers a fixed report without a database or Riot key: `{"status": "ok", "mode": "demo", "ok": true, "problems": [], "version": "0.1.0"}`.
- Times are UTC, durations in seconds. A pass in progress has `running_since`.
- The passes are those of the process serving the API: `run` fills both halves; `serve` alone runs none, and shows the last transform pass recorded in the database. `transform.last_ok_at` is read from the database at startup, so a restart keeps the last successful pass (not its duration). `transform.last_ranked_at` is the end of the last pass that ranked the players again (references, percentiles, ratings; null if none), read from the `ranking` runs of `_run_stats` at startup.
- `riot_key` is the state of the Riot API key as this process last saw it: `state` is `valid`, `missing` (no key) or `refused` (Riot answered 401/403), and `since` is when that state was first seen. It is `null` until this process has collected. Replace the key file to resume.

### `GET /api/metrics`

The catalog, ordered by `metric`: `[ { metric, label, short, description, unit, category, grain, direction, featured } ]`. `grain` is `match` or `player`, `direction` is `higher`, `lower` or `none`. `label`, `short` and `description` are the default (English) texts; `i18n` (absent without translations) holds the others, `{ "fr": { label, short, description } }`, each already complete. The response is the same whatever the language (one cache, one ETag): the front end picks the texts of its interface language.

### `GET /api/categories`

The categories of `metrics/categories.toml`, in its order: `[ { id, label, i18n? } ]`, `i18n` being `{ "fr": { label } }` (from `i18n/<lang>.toml`). Written by each pass to `category_catalog` and `category_i18n`, only when they change.

### `GET /api/ratings`

`[ { rating, label, description, i18n?, weights } ]`, ordered by name (`i18n` as for the metrics, `{ "fr": { label, description } }`). `weights` is `{ "common": {metric: weight}, "roles": {ROLE: {metric: weight}} }`; a role's table is complete (common weights it does not override included, 0 weights left out), and a role without a table uses `common`.

### `GET /api/players?period=30&role=&q=&tracked=&champion=&tier=&lp_min=&lp_max=&sort=&dir=desc&limit=50&offset=0`

The players who played in the period, with the percentiles of their main role of the period.

- `role`: main role of the period (`TOP`, `JUNGLE`, `MIDDLE`, `BOTTOM`, `UTILITY`). `q`: part of the Riot ID (case insensitive). `tracked=true|false`: players of `[collect] players` (resolved from a Riot ID) or not. `ids`: comma-separated puuids, only those players (at most 1000; present and empty: no player); the watchlist filter.
- `tier`: the latest rank is one of the tiers or divisions, comma separated (`MASTER,CHALLENGER` or `DIAMOND_I`; Riot's names, case insensitive). `lp_min` and `lp_max`: bounds on the latest league points (numbers, inclusive). A `400` for an unknown tier or a non-numeric bound.
- `sort`: `lp` (default), `games`, `winrate`, a metric name (by percentile), or `rating:<name>` (by the rating of the main role, all champions); `dir`: `desc` (default) or `asc`; missing values last. `limit` (default 50, max 500), `offset`.

```json
{ "total": 1234,
  "players": [ { "puuid": "...", "riot_id": "Name#EUW", "main_role": "JUNGLE", "tier": "CHALLENGER", "rank": "I",
                 "league_points": 1012, "games": 41, "winrate": 0.585, "tracked": true,
                 "percentiles": { "cs_per_min_10": 83.5, "gold_diff_15": 61.0 },
                 "ratings": { "overall": 72.4, "laning": 66.1 } } ] }
```

`ratings` has one score per rating the player has (main role of the period, all champions).
- `champion=<name>` (case insensitive) keeps only the players who have a rating on that champion in the period, and sorts them by it ("the best Naafiri players"): the rating is the one of `sort=rating:<name>`, else the default rating, and the sort is on the champion's score unless another sort (`lp`, `games`...) is asked. Each row then also has `champion_rating`, `champion_games` and `champion_role` (the role the champion was played most in; `role` restricts the roles looked at, as well as the main role).

`games` and `winrate` are those of the period. `tier`, `rank`, `league_points` are the latest ranked solo entry (null if none). `percentiles` has one key per metric the player has a value for (player-grain metrics: percentile of the whole history, whatever the period).

### The player plane (binary, columnar)

The front draws every player of a period without JSON: typed columns read as browser typed arrays, built directly from
`player_list` (`src/serve/plane.rs`). All integers are little-endian, every answer carries
`x-pinkward-data: <data version>` (the version of the `ETag`), and the roster, metric columns and names of one version
share the same row order (the same table, period filter and `ORDER BY player_id`; every column has `n` entries).

- `GET /api/plane?period=<days>` → `application/octet-stream`. Header (16 bytes): magic `PWP1`, u32 `n`, u32
  `period_days`, u32 `reserved` (0). Then, directly one after the other: `row` u32[n] (1 to n: the internal ids are
  63-bit hashes, the roster numbers its rows instead), `lp` u16[n] (clamped 0..65535, 0 when unranked), `games` u16[n] (clamped), `role` u8[n] (`0` TOP,
  `1` JUNGLE, `2` MIDDLE, `3` BOTTOM, `4` UTILITY, `255` unknown = main role of the period), `tier` u8[n] (`0` IRON,
  `1` BRONZE, `2` SILVER, `3` GOLD, `4` PLATINUM, `5` EMERALD, `6` DIAMOND, `7` MASTER, `8` GRANDMASTER,
  `9` CHALLENGER, `255` unranked), `flags` u8[n] (bit 0: tracked).
- `GET /api/plane/metric?period=<days>&metric=<name>` → `application/octet-stream`. Header `PWM1`, u32 `n`, u32
  `period_days`, u32 `reserved`, then u16[n]: the percentile of that metric in tenths of a point (0..1000) for the
  player's main role, `65535` when the player has none. The metric index is its position in the catalog sorted by
  metric, as in `player_list.tenths`. An unknown metric answers `404 {"error": "unknown metric"}`.
- `GET /api/plane/names?period=<days>` → `application/octet-stream`. Header `PWN1`, u32 `n`, u32 `period_days`, u32
  `bytes`, then u32 offsets[n+1] into the UTF-8 blob (`riot_id` "Name#TAG") that follows. Loaded after first paint.
- `GET /api/plane/puuid/{row}?period=<days>` → `{"puuid": "..."}`: the player of a roster row, to open their sheet
  on click (`404 {"error": "unknown player"}` outside the roster).
- `GET /api/plane/rows?period=<days>&puuids=<comma separated>` → `{"rows": [n, ...]}`: the 1-based roster rows of
  those puuids, in roster order (`ORDER BY player_id`), unknown puuids left out; at most 500 puuids (`400 {"error": ...}`
  above). Explore uses it to highlight and filter the watchlist while the plane itself stays keyed by roster rows.

### `GET /api/champions?period=&role=`

The champions played in the period (and role, optional): `[ { champion_id, champion_name, games } ]`, most played first. `champion_name` is Riot's name (what the `champion` filter takes).

### `GET /api/players/{puuid}?period=30&role=JUNGLE&champion=Nidalee`

`404 {"error": "unknown player"}` for an unknown puuid. `role` defaults to the main role of the period; `champion` (case insensitive) is optional.

```json
{ "puuid": "...", "riot_id": "Name#EUW", "tier": "...", "rank": "I", "league_points": 1012, "tracked": true,
  "games": 41, "winrate": 0.585, "main_role": "JUNGLE",
  "period_days": 30, "role": "JUNGLE", "champion": null,
  "roles": [ { "role": "JUNGLE", "games": 38 }, { "role": "MIDDLE", "games": 3 } ],
  "champions": [ { "champion_id": 76, "champion_name": "Nidalee", "games": 12, "winrate": 0.67,
                   "kills": 6.1, "deaths": 4.2, "assists": 7.3, "kda": 3.2 } ],
  "metrics": [ { "metric": "cs_per_min_10", "role": "JUNGLE", "period_days": 30, "games": 38,
                 "avg_value": 6.12, "stddev": 0.9, "percentile": 83.5, "reference_players": 412 } ],
  "recent_games": [ { "match_id": "EUW1_...", "game_start": "2026-12-13T20:15:00", "champion_name": "Nidalee",
                      "champion_id": 76, "role": "JUNGLE", "kills": 8, "deaths": 2, "assists": 9, "win": true,
                      "lp_delta": 28 } ] }
```

The `players` row's own columns come first (as in the table `players`), then the fields above. `ratings` is `[ { rating, champion, games, score, coverage } ]` for the role and period: the rating on all champions (`champion` null) then one row per rated champion, ready for a champion pool list. Unlike `metrics`, it ignores the `champion` filter.

`champion_metrics` is `[ { champion, games, metrics: { <metric>: <percentile> } } ]`: every champion of the role and period with at least `rating_min_games` games (most played first), with the percentile of the `featured` match-grain metrics on that champion's games, ranked in the role's reference like the champion filter does. It is computed in one query (one `ASOF JOIN`) and replaces one `?champion=` call per champion; it is empty when the `champion` filter is on.

`champions` are those played in the period and role (the choices of the champion filter). `metrics` are the role's, for the period; `recent_games` are the 20 latest of the period (restricted to the role of the sheet, the `role` field, and to `champion`). `lp_delta` is the LP the game won or lost when the rank history tells it for sure (`prof_lp_games`: two consecutive states of the entry differ by one game, and exactly one game of the player ended between them, after the first state's last reading and at least `lp_league_lag_s` before the second's first reading); null otherwise.

With `champion`, `metrics` are computed on the player's games on that champion only (`games`, `avg_value`, `stddev`), and `percentile` ranks that average against the same reference as without the filter (the role's reference of the period): on the fly, one player, in milliseconds. `reference_players` is the reference's size. Player-grain metrics cannot be sliced by champion and are left out then. Without a champion, a player-grain metric comes from the longest period (`period_days` says so). A role or champion never played gives `"metrics": []`.

### `GET /api/players/{puuid}/champions?period=`

`[ { champion_id, champion_name, games, winrate, kills, deaths, assists, kda } ]`, most played first.

### `GET /api/players/{puuid}/duos?period=`

Teammates met at least 3 times in the period: `[ { puuid, riot_id, games, winrate } ]`, most games first.

### `GET /api/players/{puuid}/rank-history?period=`

States of the ranked solo entry still seen in the period, oldest first: `[ { collected_at, seen_until, queue_type, tier, rank, league_points, ladder, wins, losses } ]`. `collected_at` is the first reading of the state and `seen_until` the last; repeated identical readings are not kept. `ladder` is one continuous scale (400 per tier and 100 per division up to Diamond, then 2800 + LP from Master on): Diamond I 75 LP is 2775, below Master 0 LP at 2800.

## Design decisions and measurements

Measured on 2026-12-13 with 1,478 Challenger EUW matches, release build, on a 16-thread machine capped at 1.9 GHz.

| | Value |
|---|---|
| Collection | 794 matches in 1 min 08 s (25 req/s with 32 requests in flight), no 429. The production key allows 50 req/s. |
| Flattening | 5.8 ms per match in Rust (60 ms in SQL), plus 8.7 ms of JSON parsing and 3 ms of Parquet writing |
| Storage | 37 KB per match in `data/riot` (raw JSON: 67 KB, the same flat tables inside DuckDB: 90 KB) |
| Full `transform` | 0.9 s, 215 MB of memory |
| Full `transform`, 23,578 games (2026-12-14) | transforms 64 s then metrics 48 s, 4.4 GB peak, 4.3 GB database |
| Full `transform`, 117,890 games (the same lots five times) | transforms 491 s then metrics 380 s, 4.7 GB peak with `memory_limit` 4 GB, 21 GB database (`wp_model` fitted on a 4 M-row sample) |
| One new lot (100 games) on 117,890 | transforms 17 to 38 s (machine shared with other builds), 36 models at 0.1 to 2 s each, 3 s of it in the profile models that read every game |
| One new lot (100 games) on 160,000 (2026-12-14, 8-core build machine) | 26 s of transforms (250 CPU s, 4.2 GB) with Parquet lots as collected; 9.5 s with the arrival number, compacted lots and no delete (the upstream reads went from 14 s to 1.3 s, the delete from 3 s to 0.5 s) |
| Nothing new | transforms 0.5 s |
| Metrics, 117,890 games | `metric_values` 81 to 94 s and `metric_player` 133 to 167 s, rebuilt at every pass: the slowest part by far (`metric_player` compares every player of a role with the others: quadratic) |
| Full `transform`, 1,000,041 games (2026-12-15, 8-core build machine shared with other builds, 10,007 lots not compacted) | 67 min: transforms 52 min, metrics 15 min (`metric_values` 582 M rows in 11.5 min), 7.2 GB peak with `memory_limit` 4 GB, 50 GB database, 33 GB of disk left at the lowest. Before the chunks: out of memory after 35 min (`fight_player_phase`), then `lane_minute`, then a metric |
| One new lot (100 games) on 1,000,041 | 172 s: the models of the lot under 1 s each, but 45 s of a pass with nothing new (binding the `riot_*` views to 10,007 lots per table again, and the footers of `wp_model`'s tables), and the stages recomputed in full at every pass (references, percentiles, ratings: 90 s) |
| Re-sort every 12 passes, 1,000,041 games | `metric_values` (582 M rows) 118 s, `metric_player` (121 M rows) 34 s, a range of players at a time (replaced by sorted runs) |
| 1,000,000 games again (2026-12-15, 8-core build machine, 10,000 lots not compacted: the disk could not hold a compacted copy next to the 52 GB database) | full pass 63 min (7.1 GB peak, 52 GB database). Before → after this work: a lot of 100 games 153 s → 37 to 43 s, a pass with nothing new 47 s → 2.4 s, the list of players 183 to 284 ms → 16 to 34 ms, the player sheet 68 → 26 ms. Left in a lot, in full at every pass: the reference and the percentiles 11 s, the ratings 12 s (14 million champion averages ranked by ASOF join), the models 4 s, the checkpoint 2 to 3 s |
| Full pass, 300,000 games (2026-12-15, 8-core build machine, 3,000 lots) | as collected 799 s (transforms 610, of which 81 s binding views), compacted 673 s (transforms 432, views 11 s): the files are a sixth of the pass. With this work, compacted and clustered: 410 s (transforms 254, metrics 156); `wp_credit` 87 → 45 s, `wp_model` 60 → 15 s, `lane_firsts` 45 → 11 s, `lane_minute` 33 → 18 s, inserting `metric_values` 51 → 32 s. With `memory_limit` 8 GB instead of 4: a further 10 % |
| Floor, 300,000 games (2026-12-15, 8-core build machine) | one read of every flat table with all the columns the models use: 9.4 s (events 5.7, kill damage 1.9, frames 1.2, participants 0.4). Computed straight from the raw tables, a player × game output costs 0.2 to 1.7 s (wards by phase 0.9, gold at 15:00 0.2, kill damage 1.7, shop events 1.2) where the models take 14 to 50 s. The pass is 40 times its floor: what costs is not reading but the windows, groupings and joins over tens of millions of derived rows (`wp_states`' running sums: 7 s per 100,000 games; `prof_item_backs`' two windows: 5.5 s), and writing rows (61 M rows of `metric_values` per 100,000 games take longer to write than to compute) |
| Full pass, 300,000 games (2026-12-15, 8-core build machine) | 399 → 387 s: `fight_player_kill_damage` 28 → 16 s (damage summed per kill and player before the joins), `wp_model` 15 → 7 s (fit on every core, rows read as Arrow). Tried and dropped: every match metric in one query (slower than one query per metric, and out of memory with 4 GB at 100,000 games), the buffs of `wp_states` from per-game lists instead of a RANGE window (same time), the first back from per-player lists and lambdas (12 s against 8.6) |
| Compaction, 10,000 lots of `riot_participants` → 200 files | binding the view (`DESCRIBE`) 9 s → 0.19 s, counting its rows 12 s → 0.23 s |

Decisions, and why:
- **Flat tables, not JSON, not nested types.** Averaging gold per minute over 412,550 frame rows takes 2.5 ms from flat Parquet and 995 ms from JSON (400× faster), and the flat data is 3.5 MB against 86.6 MB. Rewriting the responses as *nested* typed columns (structure inferred by DuckDB) gained almost nothing: 20 % less space and slower reads, because timeline events form a huge, sparse structure. An earlier version kept the JSON and parsed it in SQL; reading JSON needs ~1.4 GB per DuckDB thread for timelines (documents are parsed 2,048 at a time) and a full rebuild over 29,560 matches took 44 s.
- **Parquet, not DuckDB tables, for the raw data.** Parquet lots are 2.5× smaller than the same tables inside DuckDB, are read in parallel, and retention means deleting files. Measured again on 160,000 games: the raw tables in a DuckDB file are twice the size, compete with the work for the memory limit (the full transform ran out of memory at 4 GB) and cost more CPU per lot.
- **Kill damage in its own table.** The four damage lists of each champion kill (1.9 KB of JSON per kill) took 155 MB of the 184 MB of events; as flat rows they take 14 MB.
- **Percentiles against role peers with enough games.** Ranking each game among all games of the role and averaging those ranks squeezed everyone between 38 and 67; ranking averages among players with at least 10 games spreads them from 11 to 98.
