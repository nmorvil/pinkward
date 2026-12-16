#!/usr/bin/env bash
# Does a player's WPA measure impact, and do the ratings predict future impact? Builds a base from the first lots of a
# collection (hard links), computes it, runs scripts/ratings-impact.sql on it, summarises with
# scripts/ratings-impact.py and renders the PNG charts with Playwright. Report: docs/ratings-impact.md.
#
#   scripts/ratings-impact.sh                      # defaults below
#   WORK=/tmp/impact-base scripts/ratings-impact.sh   # reuse a base already computed
#
# COLLECT: data dir of a collection (read only: lots are hard-linked, nothing is written there).
# LOTS: how many of its first match lots to take (1000 ~ 99 000 games, the first lots hold complete player histories).
# SPLIT: window A before, window B after. WORK: working dir (data, config, views, out). OUT: CSV output dir.
# IMG: PNG output dir (default: docs/img of the repository).
# MEMORY: DuckDB memory_limit written to WORK/pinkward.toml (default 3GB).
# PINKWARD_BIN: a built binary.
set -euo pipefail
export LC_ALL=C

COLLECT=${COLLECT:-data}
LOTS=${LOTS:-1000}
SPLIT=${SPLIT:-2026-12-05 00:00:00}
WORK=${WORK:-$HOME/pw-wpa/impact}
root=$(cd "$(dirname "$0")/.." && pwd)
out=${OUT:-$WORK/out}
img=${IMG:-$root/docs/img}

if [ -n "${PINKWARD_BIN:-}" ]; then
    bin=$PINKWARD_BIN
else
    (cd "$root" && cargo build --release --quiet)
    target=$(cd "$root" && cargo metadata --format-version 1 --no-deps | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
    bin="$target/release/pinkward"
fi

if [ ! -f "$WORK/data/pinkward.duckdb" ]; then
    mkdir -p "$WORK/data/riot"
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
    # The build machine is shared: a lower memory limit (DuckDB spills beyond it).
    sed -e "s#^dir = .*#dir = \"$WORK/data\"#" -e "s#^memory_limit = .*#memory_limit = \"${MEMORY:-3GB}\"#" \
        "$root/pinkward.toml" > "$WORK/pinkward.toml"
    (cd "$root" && /usr/bin/time -f "transform: %e s, %M KB" nice "$bin" -c "$WORK/pinkward.toml" transform > "$WORK/transform.log")
fi

mkdir -p "$out" "$img"
# wp_states and wp_events are views: recreate them in the analysis session from their model files.
{
    echo "CREATE OR REPLACE TEMP VIEW wp_states AS"
    sed '/^--/d' "$root/transforms/wp/wp_states.sql"
    echo ";"
    echo "CREATE OR REPLACE TEMP VIEW wp_events AS"
    sed '/^--/d' "$root/transforms/wp/wp_events.sql"
    echo ";"
} > "$WORK/views.sql"
sed -e "s#@SPLIT@#$SPLIT#" -e "s#@OUT@#$out#" "$root/scripts/ratings-impact.sql" > "$WORK/analysis.sql"
(cd "$root" && /usr/bin/time -f "analysis: %e s, %M KB" "$bin" -c "$WORK/pinkward.toml" sql --setup="$(cat "$WORK/views.sql" "$WORK/analysis.sql")" "SELECT 1" > /dev/null)
python3 "$root/scripts/ratings-impact.py" "$out" "$img" > "$out/summary.txt"
cat "$out/summary.txt"
if [ -d "$root/web/node_modules/playwright" ]; then
    (cd "$root/web" && node ../scripts/ratings-impact-charts.mjs "$out/charts.html" "$img")
else
    echo "web/node_modules missing: PNG charts skipped (cd web && npm install)" >&2
fi
