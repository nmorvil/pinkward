<div align="center">

# Pinkward

**An open source scouting lab for League of Legends SoloQ.**

Collect the games of the players you follow, compute any metric you can write in SQL, rank every player against
the peers of their role, and browse it all in a fast web interface. Fork it, and it is your team's.

[![CI](https://github.com/nmorvil/pinkward/actions/workflows/ci.yml/badge.svg)](https://github.com/nmorvil/pinkward/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/nmorvil/pinkward?sort=semver)](https://github.com/nmorvil/pinkward/releases)
[![License: AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0-blue.svg)](LICENSE)

[**Live demo**](https://pinkward.gulli.ovh) ·
[Quick start](#quick-start) ·
[Make it yours](#make-it-yours) ·
[Documentation](docs/README.md)

</div>

![The scouting table: players of every role, sorted by rating, with their rank and the percentiles of key metrics](docs/img/scouting.png)

<p align="center">
  <img src="docs/img/player.png" width="72%" alt="A player sheet: ratings, rank, a radar of key metrics, strengths and weaknesses, champion pool and every metric with its percentile">
  <img src="docs/img/player-phone.png" width="24%" alt="The same player sheet on a phone">
</p>

## What a scout gets

- **A table of every player** collected, not only the ones you track: filter by role, rank, LP and champion, sort by
  any metric or rating, search by Riot ID, over 7, 14 or 30 days.
- **A player sheet**: ratings, rank and LP history, a radar of the key metrics, strengths and weaknesses, the champion
  pool with a rating per champion, duo partners, and the 79 metrics with their percentile among the role's peers.
- **Comparisons** of two players side by side, a **watchlist** that tells what moved since your last visit (shared
  between staff as a file), share cards and PNG exports.
- **Ratings you can read**: each one is a weighted mean of percentiles, its weights are shown, and the default
  weights were [checked against future win rate and LP](docs/ratings-validation.md).

## What an engineer finds

| | |
| --- | --- |
| **Rust, one binary** | `collect`, `transform`, `serve`, or `run` for all three; a rate limiter driven by Riot's own headers, a disk guard, GDPR erasure (`forget`). |
| **No JSON stored** | Every Riot response is flattened as it arrives into typed, zstd-compressed Parquet tables (`riot_participants` has 313 columns). A field Riot adds becomes a column. |
| **SQL is the product** | 48 models in `transforms/` and 79 metrics in `metrics/`, one plain SQL file each, run by DuckDB. The engine knows nothing about League of Legends. |
| **Incremental** | A pass only computes the games it has not seen: on 1.16 million games, a pass over 4,000 new ones takes ~30 s and the player list answers in 16 to 34 ms ([sizing](docs/DEPLOY.md#sizing)). |
| **Checked in milliseconds** | `pinkward check` validates every SQL header, dependency and rating weight without computing anything; CI runs it with the tests. |
| **A typed front end** | TypeScript on [Effect](https://effect.website) and [Effect UI](https://ui.effect.website): every API answer decoded with a Schema, failures as tagged errors, effects as Commands and Subscriptions, unit tests with `@effect/vitest` and end-to-end journeys with Playwright. |
| **Its own UI library** | Tables (virtualized, keyboard-driven), charts, percentile bars, rank crests, share cards: plain functions over design tokens, documented in [`docs/ui.md`](docs/ui.md). |

## How it works

```mermaid
flowchart LR
  riot[Riot API] -->|collect| flat[("Parquet<br/>riot_* tables")]
  flat -->|"transforms/*.sql"| models[(DuckDB models)]
  models -->|"metrics/*.sql"| metrics[(values and<br/>percentiles)]
  metrics -->|"ratings/*.toml"| ratings[(ratings)]
  metrics --> api[JSON API]
  ratings --> api
  api --> web[Web interface]
```

The details, the measurements behind each decision and the API reference: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).

## Quick start

### Try it without a key

```sh
docker run --rm -p 8080:8080 ghcr.io/nmorvil/pinkward demo    # then open http://localhost:8080
```

No Riot key, configuration or database: the binary serves the interface on a bundled snapshot of fictional,
anonymized players.

### Run your own lab

You need a [Riot API key](https://developer.riotgames.com/) (a personal key is enough to start; the collection
follows its rate limits and pauses cleanly when it is missing or refused).

```sh
git clone https://github.com/nmorvil/pinkward && cd pinkward
mkdir -p secrets && printf '%s\n' 'RGAPI-...' > secrets/riot_api_key   # ignored by git
# Edit pinkward.toml: your platform and region (players is optional: the leagues fill the database).
docker compose pull && docker compose up -d                          # http://localhost:8080
```

`docker compose pull` gets the published image (`ghcr.io/nmorvil/pinkward`); your `transforms/`, `metrics/`,
`ratings/`, `i18n/` and `pinkward.toml` are mounted over it, so changing SQL or ratings needs no rebuild. Changed the
Rust or the front end? `docker compose up -d --build` builds your fork (the first build compiles DuckDB: allow a
while). Sizing, the key file, protected access, updates: [`docs/DEPLOY.md`](docs/DEPLOY.md).

### From source

Rust (stable, 1.87+), a C/C++ toolchain with CMake (DuckDB is compiled from source), Node 22.

```sh
export RIOT_API_KEY=RGAPI-...
(cd web && npm ci && npm run build)   # the interface, served from web/dist
cargo run --release -- run            # collect + transform + serve, forever, on :8080
```

To preview the interface from source without a key: `cd web && npm ci && npm run dev`, then open
<http://localhost:5173/?mock=1> (the same snapshot, or `cargo run --release -- demo` after building `web/dist`).

## Make it yours

Most changes are a file, not code:

| I want to... | Edit | Guide |
| --- | --- | --- |
| add a metric | a new `metrics/<name>.sql` (a `SELECT` and a few header lines) | [Add a metric](docs/GUIDE.md#1-add-a-metric) |
| weigh a rating differently, or add one | `ratings/<name>.toml` | [Tune a rating](docs/GUIDE.md#2-tune-a-rating) |
| compute a new table for my metrics | a new `transforms/<name>.sql` | [Add a model](docs/GUIDE.md#3-add-a-model) |
| scout another region or other leagues | `pinkward.toml` | [Region and leagues](docs/GUIDE.md#4-change-the-region-or-the-leagues) |
| change the player sheet or add a screen | `PLAYER_BLOCKS` in `web/src/screens/player.ts`, `web/src/screens/pages.ts` | [Change the screens](docs/GUIDE.md#6-change-the-screens) |
| use my club's colours | `web/src/design/tokens.css` | [Changing the theme](docs/ui.md#changing-the-theme) |
| translate the interface | `i18n/<lang>.toml` and `web/src/i18n/lang/<lang>/` | [Translate](docs/GUIDE.md#7-translate) |

A metric is a `SELECT` with a header:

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

Drop it in `metrics/`, run `pinkward transform` (or keep `transform --watch` open), and it has values, percentiles
and a place in the interface. The header keys are specified in [the guide](docs/GUIDE.md#1-add-a-metric).

## Commands

Global option: `-c, --config <path>`, the configuration file (default `pinkward.toml`).

| Command | What it does | Useful flags |
|---|---|---|
| `run` | Collect, transform and serve in one process, forever. | `--no-serve` runs collect and transform only, for a separate `serve`. |
| `collect` | One collection pass over the tracked players and leagues. | `--watch` keeps collecting, one pass every `interval_minutes`. |
| `transform` | Rebuild every table from `transforms/`, `metrics/` and `ratings/`. | `--watch` recomputes on every change. |
| `serve` | HTTP API and the built front end. | |
| `demo` | Serve the built front end on the bundled sample snapshot (no config, database or Riot key). | `--addr <host:port>` (default `0.0.0.0:8080`, or `PINKWARD_ADDR`). |
| `check` | Validate `transforms/`, `metrics/` and `ratings/` (headers, names, dependencies, weights) without computing anything. | `--dir <path>` project folder (default `.`). |
| `leagues` | List the configured leagues now (all tiers and divisions), without collecting matches. | |
| `forget` | Erase a player (puuid or Riot ID) from the data and keep them from being collected again. | |
| `prune` | Remove games with no player of the configured leagues from the flat tables (stop the collection first). | `--dry-run` only counts the games and the disk space. |
| `compact` | Merge runs of consecutive Parquet lots into one file per table (stop the collection first). | `--lots-per-file <n>` (default 50). |
| `items` | Fetch the Data Dragon item list (only if its version is new). | |
| `sql` | Run one SQL statement on the database and print the rows (`EXPLAIN ANALYZE …` profiles a query). | `--repeat <n>`, `--threads <n>`, `--setup <sql>`. |

## Contributing

Issues and pull requests are welcome: [`CONTRIBUTING.md`](CONTRIBUTING.md) explains the checks to run
(`scripts/check-all.sh`), and [`docs/README.md`](docs/README.md) lists the documentation. Security issues:
[`SECURITY.md`](SECURITY.md).

## Legal

Pinkward isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone officially
involved in producing or managing Riot Games properties. Riot Games, and all associated properties are trademarks or
registered trademarks of Riot Games, Inc. Third-party assets, fonts and licenses: [`NOTICE`](NOTICE).

## License

[GNU AGPL-3.0](LICENSE). You can use Pinkward, change it and run it for your team or club, including inside a
company. If you distribute it, or let people use a modified version over a network (a hosted service), you must
publish your source code under the same license.
