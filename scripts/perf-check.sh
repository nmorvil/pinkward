#!/usr/bin/env bash
# Performance check on a frozen set of lots. Fails when a step goes over its budget, so that a slowdown is seen
# at the change that causes it, not weeks later.
#
#   scripts/perf-check.sh                     # build, then measure
#   PINKWARD_BIN=path scripts/perf-check.sh   # measure a binary built elsewhere
#
# The set: $PERF_SET/base/riot_* (the lots of the first pass) and $PERF_SET/held/riot_* (one more lot, added for the
# incremental pass), made once from a collection by `scripts/perf-set.py`. Without a set the check is skipped
# (PERF_REQUIRED=1 makes it fail instead). Budgets are wall-clock seconds; they depend on the machine and the set, so
# set yours once (BUDGET_* variables) and change them only with a reason.
set -euo pipefail
export LC_ALL=C

PERF_SET=${PERF_SET:-$HOME/pinkward-perf-set}
if [ ! -d "$PERF_SET/base" ] || [ ! -d "$PERF_SET/held" ]; then
    echo "perf-check skipped: no perf set in $PERF_SET (make one with scripts/perf-set.py)"
    [ -n "${PERF_REQUIRED:-}" ] && exit 1
    exit 0
fi
BUDGET_FULL=${BUDGET_FULL:-60}          # every model, metric and rating from scratch
BUDGET_LOT=${BUDGET_LOT:-5}             # one more lot (100 matches)
BUDGET_NOTHING=${BUDGET_NOTHING:-2}     # nothing new
BUDGET_API_MS=${BUDGET_API_MS:-50}      # slowest of the measured API routes

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-$HOME}/pinkward-perf.XXXXXX")
server=""
trap '[ -n "$server" ] && kill "$server" 2>/dev/null; [ -n "${KEEP:-}" ] && echo "kept: $work" || rm -rf "$work"' EXIT

bin="$work/pinkward"
if [ -n "${PINKWARD_BIN:-}" ]; then
    cp "$PINKWARD_BIN" "$bin"   # a binary already built (agents sharing one cargo target)
else
    (cd "$root" && cargo build --release --quiet)
    # `cargo metadata` gives the target directory actually used (a local .cargo/config.toml may set it).
    target_dir=$(cd "$root" && cargo metadata --format-version 1 --no-deps | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
    cp "$target_dir/release/pinkward" "$bin"
fi

mkdir -p "$work/data/riot"
cp -al "$PERF_SET/base/." "$work/data/riot/"
sed -e "s#^dir = .*#dir = \"$work/data\"#" -e "s#^addr = .*#addr = \"127.0.0.1:18765\"#" "$root/pinkward.toml" > "$work/pinkward.toml"

measure() { # name budget command...
    local name=$1 budget=$2; shift 2
    local start end secs
    start=$(date +%s.%N)
    (cd "$root" && "$@" > "$work/$name.log" 2>&1)
    end=$(date +%s.%N)
    secs=$(echo "$end - $start" | bc)
    printf '%-10s %7.1f s   budget %4s s   %s\n' "$name" "$secs" "$budget" \
        "$(echo "$secs > $budget" | bc | sed 's/1/OVER/;s/0/ok/')" | tee -a "$work/report"
}

echo "perf set: $PERF_SET, load $(cut -d' ' -f1-3 /proc/loadavg)"
measure full "$BUDGET_FULL" "$bin" -c "$work/pinkward.toml" transform
echo "  $(sed -n 's/.*stg_matches: \([0-9]*\) rows.*/\1 matches/p' "$work/full.log" | head -1)"
cp -al "$PERF_SET/held/." "$work/data/riot/"
measure lot "$BUDGET_LOT" "$bin" -c "$work/pinkward.toml" transform
measure nothing "$BUDGET_NOTHING" "$bin" -c "$work/pinkward.toml" transform

# API: start the server on the computed base and time a few routes (best of 3, answers computed each time).
cd "$root"
"$bin" -c "$work/pinkward.toml" serve > "$work/serve.log" 2>&1 &
server=$!
for _ in $(seq 50); do curl -sf http://127.0.0.1:18765/api/health > /dev/null && break; sleep 0.2; done
puuid=$(curl -sf 'http://127.0.0.1:18765/api/players?limit=1&sort=games' | sed -n 's/.*"puuid":"\([^"]*\)".*/\1/p' | head -1)
worst=0
for route in "/api/metrics" "/api/players?limit=50" "/api/players?limit=50&sort=gold_diff_15" \
    "/api/players/$puuid" "/api/players/$puuid/champions"; do
    best=999999
    for n in 1 2 3; do
        # the server keeps its answers while the data does not change: a parameter it ignores makes each call a cold one
        sep='?'; case "$route" in *\?*) sep='&' ;; esac
        ms=$(curl -s -m 10 -o /dev/null -w '%{time_total}' "http://127.0.0.1:18765$route${sep}cold=$n" | awk '{printf "%d", $1 * 1000}')
        [ "$ms" -lt "$best" ] && best=$ms
    done
    printf '  %-48s %5d ms\n' "${route/$puuid/<puuid>}" "$best"
    [ "$best" -gt "$worst" ] && worst=$best
done
printf '%-10s %7d ms  budget %4s ms  %s\n' api "$worst" "$BUDGET_API_MS" \
    "$([ "$worst" -gt "$BUDGET_API_MS" ] && echo OVER || echo ok)" | tee -a "$work/report"

if grep -q OVER "$work/report"; then
    echo "over budget: look at PINKWARD_TRACE=1 (or RUST_LOG=pinkward=debug) output of the step above" >&2
    exit 1
fi
