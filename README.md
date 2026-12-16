# Pinkward

[![CI](https://github.com/nmorvil/pinkward/actions/workflows/ci.yml/badge.svg)](https://github.com/nmorvil/pinkward/actions/workflows/ci.yml)
[![License: AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0-blue.svg)](LICENSE)

An open source scouting lab for League of Legends SoloQ.

**Live demo:** [pinkward.gulli.ovh](https://pinkward.gulli.ovh) (real data, English).

![Scouting screen: the player table with filters, metric columns and percentile colours](docs/img/scouting.png)
![Player sheet: a player's profile, metric grid, champion pool and recent games](docs/img/player.png)

Pinkward collects the games of the players you track from the Riot API, flattens every field Riot returns into columnar tables, and computes metrics and percentiles against each role's peers. Teams and clubs can fork it and make it their own: transforms and metrics are plain SQL files, and the interface is built from a small composable UI library.

> **Status: work in progress.** Collection, the transform engine, the metrics pipeline, the JSON API and the web screens work. `docker compose up` runs the collection loop, the transforms and the interface; see [`docs/DEPLOY.md`](docs/DEPLOY.md).

## How it works

```
Riot API ──> collect ──> data/riot/<table>/*.parquet ──> transform (SQL) ──> metrics ──> serve (JSON + web)
               │              flat, typed, zstd               DuckDB
               └── rate limiter driven by Riot's headers
```

- **One Rust binary**: see [Commands](#commands).
- **No JSON stored**: every response is flattened as it arrives into flat tables (`riot_participants` has 313 columns, `riot_frames` one row per player and minute, `riot_events`, `riot_kill_damage`…). A field Riot adds becomes a new column.
- **SQL you can edit**: one file in `transforms/` is one table; one file in `metrics/` is one metric, and it shows up in the interface on its own.
- **Percentiles that mean something**: each player's average is ranked among every player of the same role with enough games in the collected matches, not only the players you track.
- **Ratings you tune**: one file in `ratings/` is one rating, a weighted mean of a player's percentiles (weights per role, shrunk towards 50 for small samples), computed per role and per champion, to sort and find players.

How to make it yours (metrics, ratings, screens, languages): [`docs/GUIDE.md`](docs/GUIDE.md). Details, measurements and design decisions: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md). Interface: [`docs/ui.md`](docs/ui.md) (the UI library) and [`docs/effect-ui.md`](docs/effect-ui.md) ([Effect UI](https://ui.effect.website), the framework). Contributing: [`CONTRIBUTING.md`](CONTRIBUTING.md). All documentation: [`docs/README.md`](docs/README.md).

## Running it

Pinkward needs a Riot API key to collect games. A **personal key** (a registered product) does not expire, and Riot limits it to 20
requests per second and 100 per 2 minutes per region; a production key raises those limits. Pinkward's
limiter follows Riot's rate-limit headers (`[collect] max_share` keeps a margin) and the collection pauses cleanly
when the key is missing or refused; the transforms and the API keep running. See [`docs/DEPLOY.md`](docs/DEPLOY.md)
for the key file, replacing it without a restart, protected access and erasure requests, and
[Environment variables](docs/DEPLOY.md#environment-variables) for every variable.

### Try it without a Riot key

The interface ships with a bundled mock snapshot:

```sh
cd web && npm ci && npm run dev
```

Open <http://localhost:5173/?mock=1>.

### Prerequisites

- Rust (stable) and a C/C++ toolchain with CMake: the first build compiles DuckDB from source, which takes a while and a
  lot of memory. On a machine with less than 16 GB, limit the parallel jobs: `export CARGO_BUILD_JOBS=6`.
- Node 22 for the front end (`web/`).
- Docker and Docker Compose for the Docker path.
- A Riot API key only to collect games; the tests and the mock (`?mock=1`) need none.

### With Docker Compose

```sh
mkdir -p secrets
printf '%s\n' 'RGAPI-...' > secrets/riot_api_key   # or RIOT_API_KEY=... in .env
# Edit pinkward.toml: platform, region and players (the shipped file is an EUW Challenger test set to replace).
docker compose up -d --build                      # http://localhost:8080
```

`docker-compose.yml` mounts the fork's `transforms/`, `metrics/`, `ratings/`, `i18n/` and `pinkward.toml` over the image so a
club can edit its SQL and ratings without rebuilding. Data is kept in the `pinkward-data` volume. The first image
build compiles DuckDB and takes a while.

### From source

```sh
export RIOT_API_KEY=RGAPI-...
cargo run --release -- collect     # fetch the tracked players' games
cargo run --release -- transform   # build every table and metric
cargo run --release -- serve       # JSON API on 0.0.0.0:8080
# or everything, on a schedule (collect + transform + serve in one process):
cargo run --release -- run
```

The first build compiles DuckDB and takes a while.

Configuration lives in `pinkward.toml`: platform and routing region, tracked players (Riot IDs), history window, request concurrency, share of the key's rate limit, and the params your SQL reads with `getvariable()`.

Front end:

```sh
cd web && npm ci && npm run build   # served by `pinkward serve` from web/dist
npm run dev                         # or a dev server: /api goes to `pinkward serve` on :8080, or ?mock=1
```

## Commands

Global option: `-c <path>`, `--config <path>` — configuration file (default `pinkward.toml`).

| Command | What it does | Useful flags |
|---|---|---|
| `collect` | One collection pass over the tracked players and leagues. | `--watch` keeps collecting, one pass every `interval_minutes`. |
| `run` | Collect, transform and serve in one process, forever. | `--no-serve` runs collect and transform only, for a separate `serve`. |
| `leagues` | List the configured leagues now (all tiers and divisions), without collecting matches. | |
| `prune` | Remove games with no player of the configured leagues from the flat tables (stop the collection first). | `--dry-run` only counts the games and the disk space. |
| `items` | Fetch the Data Dragon item list (only if its version is new). | |
| `check` | Validate `transforms/`, `metrics/` and `ratings/` (headers, names, dependencies, weights) without computing anything. | `--dir <path>` project folder (default `.`). |
| `transform` | Rebuild every table from `transforms/`, `metrics/` and `ratings/`. | `--watch` recomputes on every change. |
| `compact` | Merge runs of consecutive Parquet lots into one file per table (stop the collection first). | `--lots-per-file <n>` lots per file (default 50). |
| `serve` | HTTP API and the built front end. | |
| `sql` | Run one SQL statement on the database and print the rows (`EXPLAIN ANALYZE …` profiles a query). | `--repeat <n>` runs it repeatedly and prints durations (default 1); `--threads <n>` sets DuckDB threads; `--setup <sql>` runs statements first. |
| `forget` | Erase a player (puuid or Riot ID) from the data and keep them from being collected again. | Takes the player puuid or Riot ID as argument. |

## Writing a metric

```sql
-- label: CS per minute at 10
-- short: CS@10
-- description: Lane and jungle CS at 10:00, divided by 10
-- direction: higher
-- unit: CS/min
-- category: lane
SELECT p.player_id, f.match_key, p.role, f.cs / 10.0 AS value
FROM stg_frames f
JOIN stg_participants p ON p.match_key = f.match_key AND p.participant_id = f.participant_id
WHERE f.minute = 10
```

The header keys, the columns each grain (`match` or `player`) must return, categories, units and translations are
specified in [`docs/GUIDE.md`](docs/GUIDE.md#1-add-a-metric).

Players and matches are integers in every model (`player_id`, `match_key`): Riot's `puuid` and `match_id` are only in the flat tables, `stg_participants`, `stg_matches` and `players` (see "Integer keys" in `docs/ARCHITECTURE.md`).

Drop the file in `metrics/`, run `transform` (or keep `transform --watch` running), and the metric gets its values, percentiles and a place in the interface.

## Built with

Built with [Rust](https://www.rust-lang.org/), [DuckDB](https://duckdb.org/), [Apache Parquet](https://parquet.apache.org/), [Effect](https://effect.website) and [Effect UI](https://ui.effect.website).

## Legal

Pinkward isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone officially involved in producing or managing Riot Games properties. Riot Games, and all associated properties are trademarks or registered trademarks of Riot Games, Inc.

Third-party assets, fonts and licenses: [`NOTICE`](NOTICE).

## License

[GNU AGPL-3.0](LICENSE). You can use Pinkward, change it and run it for your team or club, including inside a
company. If you distribute it, or let people use a modified version over a network (a hosted service), you must
publish your source code under the same license.
