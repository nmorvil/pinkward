# Notes for coding agents

Read `docs/ARCHITECTURE.md` first, `docs/ui.md` and `docs/effect-ui.md` before touching `web/`, and `docs/GUIDE.md` for how to add a metric,
a model, a rating, change the region or the leagues, track players and test the changes.
If `AGENTS.local.md` exists, read it too: it describes the local environment and overrides the commands below.

## Commands

- Before every merge: `scripts/check-all.sh` (fmt, clippy, tests, validator, `perf-check`, web format, web unit tests, web e2e).
- Rust: `cargo build`, `cargo test`, `cargo clippy --all-targets` (no warnings), `cargo fmt`.
- The first build compiles DuckDB from source (`duckdb` crate, `bundled` feature): it is long and memory hungry. Limit parallel jobs (`CARGO_BUILD_JOBS=6`) on machines with less than 16 GB of RAM.
- Front end: `cd web && npm ci && npm run build`; `npm run fmt` formats it.
- Validate the SQL/TOML files alone (milliseconds, no data computed): `./target/release/pinkward check` (`transform` runs it at the start of every pass).

## Rules

- Code, comments and documentation in English. The interface text goes through the i18n dictionary (`web/src/i18n/`).
- Few comments: explain why, not what.
- Interface: no explanatory text for what a scout already knows (see `docs/ui.md`, "Text, languages and formats").
- Secrets (the Riot API key) come from the environment (`RIOT_API_KEY`), never from a tracked file.
- Transforms and metrics are plain SQL files; keep Riot-specific knowledge out of the Rust code.
- A metric or model test is a small `tests/fixtures` payload and an expected average in `tests/metrics.toml`, run by
  `cargo test` (see `docs/GUIDE.md`).
