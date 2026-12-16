# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `pinkward demo` (and `docker run --rm -p 8080:8080 ghcr.io/nmorvil/pinkward demo`): serves the built front end
  on the bundled snapshot without a `pinkward.toml`, database or Riot key; the server marks the page in demo mode,
  `/api/health` answers `{"status":"ok","mode":"demo"}` and the interface shows a short notice with the source link.
- The Docker image is published for `linux/arm64` too (Apple silicon, ARM servers), with its SBOM and provenance.
- The binary, columnar player plane: `/api/plane` (roster columns), `/api/plane/metric` (one metric's percentiles),
  `/api/plane/names` (Riot IDs as a UTF-8 blob with offsets) and `/api/plane/puuid/{row}`, all tagged with
  `x-pinkward-data` (the data version).
- Response compression (gzip, zstd, brotli) for the API and static files, composed with the answer cache and ETags;
  cached answers keep their content type (`application/octet-stream` for the plane).

### Changed

- A smaller database, 59 → 40 GB at 1.16 million games (33 GB of data): the staging tables keep only the columns
  and events something reads, the win probability credit is kept per player and game (`wp_player_game`, `wp_credit` becomes a
  view), and `lane_minute` and `lane_firsts` keep only the minutes and levels of `[params] lane_minutes` and
  `lane_levels` (`-- keeps:`, a metric asking for another one is refused by `pinkward check` with the value to add).
- A param change recomputes only the models and metrics whose SQL reads it, not every model.
- `[params]` can be lists.

### Fixed

- `pinkward run` no longer fails every transform after a pass that spilled to disk ("Cannot switch temporary
  directory after the current one has been used").
- The API's answer cache and ETags hold between transform passes: the collection no longer invalidates them, and the collector's database calls run on the blocking pool so a long transform pass does not stall the API.

### Upgrading

- Add `lane_minutes = [5, 10, 15]` and `lane_levels = [2, 6]` to `[params]` of your `pinkward.toml` (`pinkward check`
  says so otherwise). The first pass rebuilds the models once.

## [0.1.0] - 2026-12-16

The first release: the image is `ghcr.io/nmorvil/pinkward:0.1.0`.

### Added

- One Rust binary (`collect`, `transform`, `serve`, `run`, `check`, `leagues`, `prune`, `compact`, `items`, `sql`,
  `forget`) that collects SoloQ games from the Riot API, flattens every response into zstd Parquet tables, computes
  SQL transforms, metrics and ratings with DuckDB, and serves a JSON API with the built front end.
- SQL transform models in `transforms/`, SQL metrics in `metrics/` with a validated header, configurable categories
  (`metrics/categories.toml`) and translations (`i18n/<lang>.toml`), and weighted ratings in `ratings/`.
- Per-role percentiles against every collected player with enough games, precomputed periods, champion averages,
  rating shrinkage and incremental transform passes.
- Collection loop with rate limiting driven by Riot's headers, tracked players and ranked leagues (apex tiers and
  full division listings), key replacement without restart, disk-space guard, player erasure (`forget`) and lot
  compaction.
- Plain SQL validator (`check`) with tests on synthetic projects and fixture payloads (`tests/metrics.toml`).
- Web interface built with Effect UI: scouting table, player sheet, comparison, watchlist, command palette, share
  cards, charts and PNG export, mock mode (`?mock=1`), development showcase (`#/kit`) and typed i18n.
- Docker Compose deployment with mounted fork SQL/TOML and data volume; CI workflow, formatting, lint, unit,
  end-to-end and performance checks.
- Documentation for forks (guide, architecture, deployment, UI library, Effect UI, ratings studies), contributing
  guide, issue and pull request templates.
- GNU AGPL-3.0 license and third-party notices.
- Effect UI vendored as a locked snapshot in `web/vendor/`; the interface ships in English, and a language is a
  folder of `web/src/i18n/lang/` and a file of `i18n/` (`?lang=<tag>`).
- A release workflow: a `v*` tag publishes the Docker image on GitHub's registry and a GitHub release.

### Security

- The Riot API key is read from the environment or a file, never from a tracked file; optional shared-password HTTP
  Basic authentication protects an instance.

[Unreleased]: https://github.com/nmorvil/pinkward/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/nmorvil/pinkward/releases/tag/v0.1.0
