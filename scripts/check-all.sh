#!/usr/bin/env bash
# Everything to run before merging: formatting, lints, tests, the SQL/TOML validator and the performance check.
# Run from anywhere: scripts/check-all.sh .
set -euo pipefail
export LC_ALL=C

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
jobs=${JOBS:-6}

echo "== cargo fmt --check"
cargo fmt --check

echo "== cargo clippy"
cargo clippy -j "$jobs" --all-targets -- -D warnings

echo "== cargo test"
touch src/*.rs
cargo test -j "$jobs"

echo "== pinkward check"
touch src/*.rs
cargo build --release -j "$jobs" --quiet
# `cargo metadata` gives the target directory actually used (a local .cargo/config.toml may set it).
target_dir=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
bin="$target_dir/release/pinkward"
"$bin" check --dir "$root"

echo "== perf-check"
PINKWARD_BIN="$bin" "$root/scripts/perf-check.sh"

echo "== web e2e"
(cd web && { [ -d node_modules ] || npm install --no-audit --no-fund; })
(cd web && npm run e2e)

echo "all checks passed"
