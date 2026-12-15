# Pinkward

An open source scouting lab for League of Legends SoloQ.

Pinkward collects the games of the players you track from the Riot API, flattens every field Riot returns into columnar tables, and computes metrics and percentiles against each role's peers. Teams and clubs can fork it and make it their own: transforms and metrics are plain SQL files, and the interface is built from a small composable UI library.

> **Status: work in progress.** Collection, the transform engine, the metrics pipeline, the JSON API and the web screens work. `docker compose up` runs the collection loop, the transforms and the interface; see [`docs/DEPLOY.md`](docs/DEPLOY.md).

## How it works

```
Riot API ──> collect ──> data/riot/<table>/*.parquet ──> transform (SQL) ──> metrics ──> serve (JSON + web)
               │              flat, typed, zstd               DuckDB
               └── rate limiter driven by Riot's headers
```

- **One Rust binary** with `collect`, `transform`, `serve` and `run` (all three, forever).
- **No JSON stored**: every response is flattened as it arrives into flat tables (`riot_participants` has 313 columns, `riot_frames` one row per player and minute, `riot_events`, `riot_kill_damage`…). A field Riot adds becomes a new column.
- **SQL you can edit**: one file in `transforms/` is one table; one file in `metrics/` is one metric, and it shows up in the interface on its own.
- **Percentiles that mean something**: each player's average is ranked among every player of the same role with enough games in the collected matches, not only the players you track.
- **Ratings you tune**: one file in `ratings/` is one rating, a weighted mean of a player's percentiles (weights per role, shrunk towards 50 for small samples), computed per role and per champion, to sort and find players.

How to make it yours (metrics, ratings, screens, languages): [`docs/GUIDE.md`](docs/GUIDE.md). Details, measurements and design decisions: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md). Interface: [`docs/ui.md`](docs/ui.md) (the UI library) and [`docs/effect-ui.md`](docs/effect-ui.md) ([Effect UI](https://ui.effect.website), the framework). Contributing: [`CONTRIBUTING.md`](CONTRIBUTING.md).

## Running it

Pinkward needs a Riot API key. A **personal key** (a registered product) does not expire, and Riot limits it to 20
requests per second and 100 per 2 minutes per region; a production key raises those limits. Pinkward's
limiter follows Riot's rate-limit headers (`[collect] max_share` keeps a margin) and the collection pauses cleanly
when the key is missing or refused; the transforms and the API keep running. See [`docs/DEPLOY.md`](docs/DEPLOY.md)
for the key file, replacing it without a restart, the protected-access option and erasure requests (`pinkward
forget`).

### With Docker Compose

```sh
mkdir -p secrets
printf '%s\n' 'RGAPI-...' > secrets/riot_api_key   # or RIOT_API_KEY=... in .env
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

## Writing a metric

```sql
-- label: CS per minute at 10
-- description: Lane and jungle CS at 10:00, divided by 10
-- direction: higher
-- unit: CS/min
-- category: lane
SELECT p.player_id, f.match_key, p.role, f.cs / 10.0 AS value
FROM stg_frames f
JOIN stg_participants p ON p.match_key = f.match_key AND p.participant_id = f.participant_id
WHERE f.minute = 10
```

A metric that only makes sense per player (pool size, tilt...) adds `-- grain: player` and returns `player_id, role, value, games` instead, `games` being the number of games the value rests on. `-- category:` (`lane`, `combat`, `survival`, `objectives`, `vision`, `economy`, `profile`, `impact`) groups metrics in the interface. `-- direction:` says which way is good (`higher`, `lower`, or `none` for a metric with no good side, such as the time of the first back: its percentile is still computed but never judged), and `-- featured: true` makes it a column of the overview.

Players and matches are integers in every model (`player_id`, `match_key`): Riot's `puuid` and `match_id` are only in the flat tables, `stg_participants`, `stg_matches` and `players` (see "Integer keys" in `docs/ARCHITECTURE.md`).

Drop the file in `metrics/`, run `transform` (or keep `transform --watch` running), and the metric gets its values, percentiles and a place in the interface.

## License

[GNU AGPL-3.0](LICENSE). You can use Pinkward, change it and run it for your team or club, including inside a
company. If you distribute it, or let people use a modified version over a network (a hosted service), you must
publish your source code under the same license.
