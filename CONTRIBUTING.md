# Contributing

Thanks for helping. Pinkward is meant to be forked: most changes a team wants (a metric, a rating, a screen, a
language) need no change to the engine, and `docs/GUIDE.md` shows how. Contributions back are welcome when they are
useful to other teams: a metric with a clear definition, a fix, a language, a faster query, a clearer doc.

## Set up

- Rust (stable) and a C++ toolchain with CMake: the first build compiles DuckDB from source, which takes a while and
  a lot of memory. On a machine with less than 16 GB, limit the parallel jobs: `export CARGO_BUILD_JOBS=6`.
- Node 22 for the interface (`web/`): `cd web && npm ci`.
- A Riot API key only if you collect games (`RIOT_API_KEY`); the tests and the interface's mock (`?mock=1`) need none.
  All variables are listed in [Environment variables](docs/DEPLOY.md#environment-variables).

Read `docs/ARCHITECTURE.md` for the engine, `docs/ui.md` and `docs/effect-ui.md` before touching `web/`.

## Before opening a pull request

```sh
scripts/check-all.sh
```

It runs Rust formatting, clippy, the tests (with the metric expectations of `tests/metrics.toml`), the SQL/TOML
validator, the performance check, and the front end's formatting, unit tests and end-to-end tests. The CI runs the
same checks except the performance one, which needs a frozen set of real games: make one once with
`scripts/perf-set.py` (see the top of `scripts/perf-check.sh`) and run it locally when you touch the engine, a
transform or a metric. A pull request that makes a step slower says so, with the numbers.

## Guidelines

- Code, comments and docs in English; every text of the interface goes through `web/src/i18n/`.
- Few comments: explain why, not what.
- Riot-specific knowledge lives in the SQL files (`transforms/`, `metrics/`), not in the Rust engine.
- A new metric comes with its expected value on the fixtures (`tests/metrics.toml`) and uses no Riot-computed
  indicator whose formula is unknown (`challenges_*`, `visionScore`).
- The interface shows values, not explanations: scouts know the game (`docs/ui.md`).
- Secrets come from the environment, never from a tracked file.
- One topic per pull request; describe what changes for a user and how you checked it.

## License

By contributing, you agree that your contribution is licensed under the [GNU AGPL-3.0](LICENSE), like the rest of the
project.
