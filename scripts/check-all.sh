#!/usr/bin/env bash
# Everything to run before merging: formatting, lints, tests, the SQL/TOML validator, the performance check and the
# web format, unit tests and end-to-end tests.
# Run from anywhere. Cargo reads CARGO_BUILD_JOBS (e.g. 6 on a machine with little memory: DuckDB is C++).
set -euo pipefail
export LC_ALL=C

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

echo "== cargo fmt --check"
cargo fmt --check

echo "== cargo clippy"
cargo clippy --all-targets -- -D warnings

echo "== cargo test"
cargo test

echo "== pinkward check"
cargo build --release --quiet
# `cargo metadata` gives the target directory actually used (a local .cargo/config.toml may set it).
target_dir=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
bin="$target_dir/release/pinkward"
"$bin" check --dir "$root"

echo "== perf-check"
PINKWARD_BIN="$bin" "$root/scripts/perf-check.sh"

echo "== web format, unit tests and e2e"
(cd web && { [ -d node_modules ] || npm install --no-audit --no-fund; })
(cd web && npm run fmt:check)
(cd web && npm test)
(cd web && npm run e2e)

echo "all checks passed"
