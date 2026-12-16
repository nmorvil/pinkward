# Deploying Pinkward

Pinkward runs as one process: the collection loop, the SQL transforms and the HTTP API/front end (`pinkward run`).
DuckDB allows one process per data directory, so `docker-compose.yml` runs that single service; the API stays
available while a pass computes.

## Run locally (Docker Compose)

```sh
mkdir -p secrets
# Recommended: a file, so the key can be replaced without a restart (see below).
printf '%s\n' 'RGAPI-...' > secrets/riot_api_key
docker compose pull            # the published image, ghcr.io/nmorvil/pinkward (one per release, and latest)
docker compose up -d
```

Open <http://localhost:8080> (change the published port with `PINKWARD_PORT=8090`). Data lives in the named
volume `pinkward-data` (`/app/data`: raw Parquet lots, `pinkward.duckdb`). Logs: `docker compose logs -f pinkward`.

The image is a small runtime (`debian:bookworm-slim`) with the release binary, the built front end in
`/app/web/dist`, and the default `transforms/`, `metrics/`, `ratings/`, `i18n/` and `pinkward.toml`. `docker-compose.yml`
mounts your fork's copies of those five paths over the image, so a club can change metrics, ratings, transforms
or configuration and only restart the service (`docker compose restart pinkward`); the next pass rebuilds the
tables. A fork that changed the Rust code or the front end builds its own image (it compiles DuckDB, the first build
is long); set `PINKWARD_IMAGE=pinkward:local` in `.env` to keep it apart from the published one:

```sh
docker compose up -d --build
# or on a build machine:
docker --context <remote> build -t pinkward:local .
```

The dependencies (including DuckDB) are compiled in a separate layer, so changing `src/` only recompiles the
`pinkward` crate: a few minutes instead of ~30. The dependency build directory is kept in a BuildKit cache
(`--mount=type=cache,id=pinkward-target`), so a changed `Cargo.toml` or `Cargo.lock` only rebuilds what changed,
not DuckDB's C++ (under a minute on a warm cache); only a cold cache recompiles DuckDB from source.

Without Docker: `cargo build --release`, `cd web && npm ci && npm run build`, then
`RIOT_API_KEY=... ./target/release/pinkward run` from the repository root (or `collect`, `transform`, `serve`).

## Environment variables

All environment variables read by Pinkward, Docker Compose, the front-end dev server and the scripts. See
[`.env.example`](../.env.example) for a commented template; `docker-compose.yml` reads `.env` next to it.

| Variable | Default | Purpose |
|---|---|---|
| `RIOT_API_KEY` | unset | Riot API key value; used when `RIOT_API_KEY_FILE` is unset, missing or empty. |
| `RIOT_API_KEY_FILE` | unset (Docker image: `/run/secrets/riot_api_key`) | Path to a file holding the Riot API key. Read again at every collection pass; takes precedence over `RIOT_API_KEY` when the file exists and is not empty. |
| `PINKWARD_PASSWORD` | empty (off) | Shared password for HTTP Basic authentication on the whole instance (front, API, `/api/health`). Any user name is accepted. |
| `PINKWARD_ADDR` | `0.0.0.0:8080` | Listen address of `pinkward demo`; the `--addr` flag overrides it. |
| `PINKWARD_NOW` | unset (current time) | Epoch microseconds used as "now" by the transform pass (periods, metrics, ratings), to compare two passes run at different times. |
| `PINKWARD_TRACE` | unset | When set (e.g. `1`), logs transform timing and memory traces at debug level (like `RUST_LOG=pinkward=debug`). |
| `RUST_LOG` | `warn,pinkward=info` | Tracing filter (EnvFilter syntax). Logs go to stderr. |
| `PINKWARD_LOG_FORMAT` | human-readable | `json` logs one JSON object per line on stderr instead of human-readable lines. |
| `PINKWARD_IMAGE` | `ghcr.io/nmorvil/pinkward:latest` | The image `docker-compose.yml` pulls, or tags when it builds. |
| `PINKWARD_PORT` | `8080` | Host port published by `docker-compose.yml` (the container listens on 8080). |
| `PINKWARD_API` | `http://127.0.0.1:8080` | Target of the `/api` proxy in `cd web && npm run dev`. |
| `CARGO_BUILD_JOBS` | Cargo default | Parallel compilation jobs; lower it on machines with little memory (DuckDB is C++). |
| `PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD` | `1` in the Docker web build | Skips the Playwright browser download during `npm ci` when building the front end in Docker. |
| `PINKWARD_BIN` | unset (scripts build a release binary) | Path to an already built binary used by `scripts/perf-check.sh` and the ratings study scripts. |
| `PERF_SET` | `$HOME/pinkward-perf-set` | Frozen performance set directory (`scripts/perf-check.sh`, `scripts/perf-set.py`). |
| `PERF_REQUIRED` | unset | When set, `scripts/perf-check.sh` fails instead of skipping if `PERF_SET` is missing. |
| `BUDGET_FULL` | `60` | Full-pass budget in seconds for `scripts/perf-check.sh`. |
| `BUDGET_LOT` | `5` | One-new-lot budget in seconds. |
| `BUDGET_NOTHING` | `2` | Nothing-new budget in seconds. |
| `BUDGET_API_MS` | `50` | Slowest measured API route budget in ms. |
| `KEEP` | unset | Keeps the temporary work directory of `scripts/perf-check.sh` or the computed base of `scripts/ratings-validation.sh`. |
| `WORK` | `$HOME/pw-wpa/impact` (impact), `$HOME/pinkward-ratings-validation` (validation) | Working directory of the ratings study scripts. |
| `OUT` | `$WORK/out` | CSV output directory of the ratings study scripts. |
| `IMG` | `docs/img` | Chart image output directory of the ratings study scripts. |
| `COLLECT` | `data` | Collection data directory that the ratings study scripts hard-link from (read-only). |
| `LOTS` | `1000` | Number of first match lots the ratings study scripts take. |
| `SPLIT` | `2026-12-05 00:00:00` (impact), `2026-12-01 00:00:00` (validation) | Time split of the ratings study scripts. |
| `MEMORY` | `3GB` | DuckDB `memory_limit` in the configuration copied by the ratings study scripts. |
| `BASE` | unset | Flat tables directory (such as a performance set) used whole by `scripts/ratings-validation.sh`. |
| `LEAGUE` | `$WORK/data/riot/riot_league` | Ranked snapshot directory used as the LP target by `scripts/ratings-validation.sh`. |

## Sizing

Measured on a 16-core server (AMD EPYC, 15 GB of RAM, `memory_limit = "8GB"`) with 1,160,000 games (2026-12-16):

| | Size | Where |
|---|---|---|
| Flat tables (`data/riot`, compacted) | 40 GB | any disk: a full pass reads each file once, in order |
| Derived database (`data/pinkward.duckdb`) | 40 GB (33 GB of data, the rest free blocks the next passes reuse) | a fast disk (SSD) |
| DuckDB's spill (`data/tmp`) | up to ~10 GB during a full pass, empty between passes | same disk as the database |

Both grow about linearly with the games: count **~70 GB per million games**, plus the spill. A team following a few
hundred players over a season stays far below: 100,000 games is ~7 GB.

| Pass | Time on 1,160,000 games |
|---|---|
| Incremental (a collection pass of ~4,000 new games) | ~30 s: models 9 s, metrics and percentiles 16 s, ratings at most hourly (`rank_interval_minutes`) |
| Full (first start, or a changed model that every metric reads) | 18 min: models 13, metrics 4, the rest 1 |

- **Memory**: `[storage] memory_limit` bounds DuckDB, and the process stays within it (the fit of `wp_model` lowers it
  while its rows are in memory). Give the container about 2 GB more than the limit. With `memory_limit = "4GB"` and
  the database on a slow network disk, models spilled to it and the full pass did not finish in 25 minutes; keep
  the database on an SSD.
- **Disks**: `data/riot` can live on a larger, slower disk mounted inside the volume
  (`-v /big/disk/riot:/app/data/riot`).
- **First start on existing lots**: merging 10,700 lots into large files (`pinkward compact`, done by `run` on its own)
  took 30 minutes on a network disk reading 60 to 200 MB/s. It happens once.

## Riot API key and rate limits

A **personal key** (a registered Riot product, not yet approved) does **not** expire on its own, but Riot can refuse or revoke it. Personal keys allow **20 requests per second and 100 requests per 2
minutes per region**. Pinkward's rate limiter adopts the limits and counts Riot sends in
`x-app-rate-limit` / `x-method-rate-limit` headers and applies `[collect] max_share` (0.9 by default) as a margin;
at 0.9 that is 18 req/s and 90 req/2 min. The sustained limit is the 2-minute window: 100 requests / 120 s =
0.83 req/s, 3,000 req/hour, **72,000 requests/day per region**.

- Each new game costs 2 requests (`match` + `timeline`). The theoretical ceiling is therefore **36,000 games/day**
  (~25 games/min) if every request fetched games.
- Listing players costs requests too: every pass lists the apex tiers (3 requests), each tracked player (league
  entries + match ids pagination), and `crawl_per_pass` players of the other tiers (1 match-ids request each, plus
  one per 100 match ids). For example, the defaults (30-minute interval, `crawl_per_pass = 2000`) would ask
  48 × 2000 = 96,000 listing requests/day, more than the whole quota. Tune `crawl_per_pass` and
  `interval_minutes` to the quota: with a 60-minute interval and `crawl_per_pass = 1000`, listings cost
  24,000 req/day, leaving 48,000 for ~24,000 new games/day; with a 30-minute interval, use around
  `crawl_per_pass = 500` for the same result. A daily DIAMOND+ refresh costs ~780 requests (~1 % of the quota).
  Realistically expect **about 20,000–24,000 games/day per region** in steady state; a second region has its own
  per-region quota.

**Key source.** Put the key in `secrets/riot_api_key` (recommended) or in `.env` (`RIOT_API_KEY=...`); see
[Environment variables](#environment-variables) for the precedence. The Docker image sets
`RIOT_API_KEY_FILE=/run/secrets/riot_api_key`, and `docker-compose.yml` mounts `./secrets` there.

**Replacing the key without a restart.** The key is read again at the start of every collection pass, and a sleeping
loop checks it every 10 seconds. Overwrite `secrets/riot_api_key` in place by truncating the file (`./secrets` is
mounted read-only at `/run/secrets` in the container):

```sh
printf '%s\n' 'RGAPI-new-key' > secrets/riot_api_key
```

The next pass uses the new key immediately, even if the previous one was refused. Changing an environment variable
in `.env` requires `docker compose up -d` (recreate the container).

**Refused key.** On HTTP 401/403 the pass stops at once (no further request is sent with that key), the error is
logged and the collection is paused; the transform, the API and the front continue normally. The key state is in
`GET /api/health` under `riot_key`, whose payload and states are documented in the
[health reference](ARCHITECTURE.md#get-apihealth). Replace the key file to resume.

## Protected access (optional)

Set `PINKWARD_PASSWORD` (in `.env`; see [Environment variables](#environment-variables)) to require HTTP Basic
authentication on the whole instance (front, API and `/api/health`); leave it empty to disable. The user name is
ignored, the password is the shared one:

```sh
# .env
PINKWARD_PASSWORD=choose-a-long-password
curl -u club:PASSWORD http://localhost:8080/api/health
```

Put the service behind an HTTPS reverse proxy (Caddy, nginx...) before exposing it: Basic credentials must not
travel in clear text. A shared password is enough for an instance limited to invited clubs; the browser asks for
it once.

## Erasure requests (`pinkward forget`)

For a Riot erasure request, forget a player by puuid or Riot ID (`name#tag`). Stop the service first (the database
is locked by the running process):

```sh
docker compose stop pinkward
docker compose run --rm --no-deps pinkward forget 'Player#EUW'
# or a puuid:
docker compose run --rm --no-deps pinkward forget 'xxxxxxxx-...'
docker compose start pinkward
```

Without Docker: `pinkward -c pinkward.toml forget 'Player#EUW'`.

What it does:

1. Resolves the Riot ID to a puuid from the raw tables (or `_state_players`/`players`) when one exists, and keeps
   the identifier in the persistent `_forgotten` table (`data/pinkward.duckdb`), whether or not data was found.
2. Rewrites the affected Parquet lots of `riot_participants`, `riot_frames`, `riot_events`, `riot_kill_damage`,
   `riot_league` and `riot_accounts` to remove the player's rows (the match rows and the other nine players stay,
   so the games remain valid for everyone else; events where the forgotten player was involved are removed).
3. Deletes the player's rows from every derived table (`player_id`/`puuid` columns) and clears the model, metric and
   rating state, then runs a full `transform` so every aggregate, reference distribution and rating is recomputed
   without them. On a large lab this rebuild can take a long time.
4. From then on the collector skips the player (tracked Riot ID, league lists, crawls), removes them from any newly
   collected match and timeline before flattening (`collect::forget::scrub`), and never writes their account or rank
   rows. Matches already in `_state_matches` are not collected again; new matches of other players are scrubbed.

The `_forgotten` table is the permanent list; keep the data volume across updates.

## Updating

```sh
git pull
docker compose pull            # or `docker compose build` for a fork that builds its own image
docker compose up -d
```

A release (`vX.Y.Z` tag) publishes `ghcr.io/nmorvil/pinkward:X.Y.Z`, `:X.Y` and `:latest`; to stay on one version,
set `PINKWARD_IMAGE=ghcr.io/nmorvil/pinkward:X.Y.Z`. What changed: [`CHANGELOG.md`](../CHANGELOG.md).

The named volume (raw Parquet lots and the database) is kept. Back it up before an update if it matters:
`docker run --rm -v pinkward-data:/data -v "$PWD":/backup alpine tar czf /backup/pinkward-data.tgz -C /data .`
(adapt the volume name to the Compose project prefix if needed, e.g. `pinkward-v1-docker_pinkward-data`).
Derived tables are rebuilt when schema or SQL changes; the raw lots are the source of truth.
