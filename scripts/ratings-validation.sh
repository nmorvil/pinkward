#!/usr/bin/env bash
# Do the ratings predict anything? Builds a base from the first lots of a collection (hard links), computes it, runs
# scripts/ratings-validation.sql on it and summarises with scripts/ratings-validation.py. Report: docs/ratings-validation.md.
#
#   scripts/ratings-validation.sh                 # defaults below
#   LOTS=150 SPLIT='2026-12-01' WORK=/tmp/validation-work scripts/ratings-validation.sh
#
# COLLECT: data dir of a collection (read only: lots are hard-linked, nothing is written there).
# BASE: a flat-tables dir (for instance a perf set) to take whole; skips the lot selection below.
# LOTS: how many of its first match lots to take (1000 ≈ 100k games; the first lots hold the complete histories of
# the first players read). SPLIT: ratings before, targets after.
# LEAGUE: ranked-snapshot directory of the LP target (default: the copy in WORK/data/riot; point it to a longer
# history, e.g. $COLLECT/riot/riot_league, when BASE is a perf set whose own league folder spans too few hours).
# MEMORY: DuckDB memory_limit written to WORK/pinkward.toml (default 3GB).
# PINKWARD_BIN: a built binary (default: cargo build --release). KEEP=1 keeps the base; OUT: dir of the CSVs;
# IMG: SVG output dir (default: docs/img of the repository).
set -euo pipefail
export LC_ALL=C

COLLECT=${COLLECT:-data}
BASE=${BASE:-}
LOTS=${LOTS:-1000}
SPLIT=${SPLIT:-2026-12-01 00:00:00}
WORK=${WORK:-$HOME/pinkward-ratings-validation}
root=$(cd "$(dirname "$0")/.." && pwd)
out=${OUT:-$WORK/out}   # CSVs of the analysis (not tracked)
img=${IMG:-$root/docs/img}
league=${LEAGUE:-$WORK/data/riot/riot_league}   # ranked snapshots read as the LP target

if [ -n "${PINKWARD_BIN:-}" ]; then
    bin=$PINKWARD_BIN
else
    (cd "$root" && cargo build --release --quiet)
    target=$(cd "$root" && cargo metadata --format-version 1 --no-deps | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
    bin="$target/release/pinkward"
fi

if [ ! -f "$WORK/data/pinkward.duckdb" ]; then
    mkdir -p "$WORK/data/riot"
    if [ -n "$BASE" ]; then
        cp -al "$BASE"/riot_* "$WORK/data/riot/"
    else
        # The first LOTS match lots by name (= by arrival); a compacted file counts for the lots it merged. Every table
        # has the same lot names, and riot_league / riot_accounts / riot_items are taken whole.
        (cd "$COLLECT/riot/riot_matches" && ls -1 */lot-*.parquet | sort -t/ -k2 | awk -v n="$LOTS" "NR <= n") > "$WORK/lots.txt"
        for t in "$COLLECT"/riot/riot_*; do
            name=$(basename "$t")
            case $name in
                riot_league|riot_accounts|riot_items) cp -al "$t" "$WORK/data/riot/" ;;
                *) while read -r f; do
                       [ -f "$t/$f" ] || continue
                       mkdir -p "$WORK/data/riot/$name/$(dirname "$f")"
                       ln "$t/$f" "$WORK/data/riot/$name/$f"
                   done < "$WORK/lots.txt" ;;
            esac
        done
    fi
    # The build machine is shared: a lower memory limit (DuckDB spills beyond it).
    sed -e "s#^dir = .*#dir = \"$WORK/data\"#" -e "s#^memory_limit = .*#memory_limit = \"${MEMORY:-3GB}\"#" \
        "$root/pinkward.toml" > "$WORK/pinkward.toml"
    (cd "$root" && /usr/bin/time -f "transform: %e s, %M KB" nice "$bin" -c "$WORK/pinkward.toml" transform > "$WORK/transform.log")
fi

mkdir -p "$out" "$img"
sql=$(sed -e "s#@SPLIT@#$SPLIT#" -e "s#@OUT@#$out#" -e "s#@LEAGUE@#$league/*/*.parquet#" \
    "$root/scripts/ratings-validation.sql")
(cd "$root" && /usr/bin/time -f "analysis: %e s, %M KB" "$bin" -c "$WORK/pinkward.toml" sql --setup="$sql" "SELECT 1" > /dev/null)
python3 "$root/scripts/ratings-validation.py" "$out" "$img"
[ -n "${KEEP:-}" ] || rm -rf "$WORK/data"
