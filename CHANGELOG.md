# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-16

The first public release: the image is `ghcr.io/nmorvil/pinkward:0.1.0` (`linux/amd64` and `linux/arm64`, with
its SBOM and provenance).

### Added

- One Rust binary (`collect`, `transform`, `serve`, `run`, `check`, `leagues`, `prune`, `compact`, `items`, `sql`,
  `forget`, `demo`) that collects SoloQ games from the Riot API, flattens every response into zstd Parquet tables, computes
  SQL transforms, metrics and ratings with DuckDB, and serves a JSON API with the built front end.
- SQL transform models in `transforms/`, SQL metrics in `metrics/` with a validated header, configurable categories
  (`metrics/categories.toml`) and translations (`i18n/<lang>.toml`), and weighted ratings in `ratings/`.
- Per-role percentiles against every collected player with enough games, precomputed periods, champion averages,
  rating shrinkage and incremental transform passes.
- Collection loop with rate limiting driven by Riot's headers, tracked players and ranked leagues (apex tiers and
  full division listings), key replacement without restart, disk-space guard, player erasure (`forget`) and lot
  compaction.
- Plain SQL validator (`check`) with tests on synthetic projects and fixture payloads (`tests/metrics.toml`).
- Web interface built with Effect UI: home page, scouting table, Explore (every player of the period on two metrics,
  drawn with WebGL2, with area selection), metric pages, player sheet, comparison, watchlist, command palette, share
  cards, charts and PNG export, one filter bar on every screen, mock mode (`?mock=1`), development showcase
  (`#/kit`) and typed i18n.
- `pinkward demo` (`docker run --rm -p 8080:8080 ghcr.io/nmorvil/pinkward demo`): the interface on a bundled
  snapshot of fictional players, without configuration, database or Riot key.
- A JSON API with a binary, columnar player plane (`/api/plane*`), response compression and an answer cache with
  ETags kept between transform passes; structured logs through `tracing` (`PINKWARD_LOG_FORMAT=json`).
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
