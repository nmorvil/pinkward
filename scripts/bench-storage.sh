#!/bin/bash
# Storage benchmark. Runs outside the repo:
#   bench-storage.sh setup                      freeze the collected lots (hard links, nothing is written to the collection)
#   bench-storage.sh variant NAME MODE ARRIVAL  MODE: parquet | compact ; ARRIVAL: 0 | 1 (writes arrival = false/true in the variant's config)
# Everything lands in $B (default ~/bench-storage), logs in $B/logs. A variant deletes its own data at the end.
set -u
B=${B:-$HOME/bench-storage}
SRC=${SRC:-data/riot}
REPO=$(cd "$(dirname "$0")/.." && pwd)
BIN=$B/pinkward
HELD=${HELD:-4}          # lots kept aside, added one by one (100 matches each)
FULL_REPS=${FULL_REPS:-1}
mkdir -p "$B/logs"

setup() {
  rm -rf "$B/frozen" "$B/work"; mkdir -p "$B/frozen" "$B/work"
  cp -al "$SRC" "$B/frozen/riot"
  find "$B/frozen/riot" -name '*.tmp' -delete
  cp -r "$REPO/transforms" "$REPO/metrics" "$B/work/"
  cp "$REPO/pinkward.toml" "$B/pinkward.base.toml"
  (cd "$B/frozen/riot" && find . -name '*.parquet' | sed 's|^\./||' | sort) > "$B/all.txt"
  if [ -n "${MAXLOTS:-}" ]; then   # keep the first MAXLOTS lots only (the collection keeps growing)
    cutoff=$(grep '^riot_matches/' "$B/all.txt" | sed -E 's/.*lot-([0-9T]+)\.parquet/\1/' | sort | sed -n "${MAXLOTS}p")
    awk -v c="$cutoff" '{ match($0, /lot-[0-9T]+/); if (substr($0, RSTART + 4, RLENGTH - 4) <= c) print }' "$B/all.txt" > "$B/all2.txt"; mv "$B/all2.txt" "$B/all.txt"
  fi
  # the newest stamps: held back, added one at a time (the very newest is dropped: it may be half written)
  grep '^riot_matches/' "$B/all.txt" | sed -E 's/.*lot-([0-9T]+)\.parquet/\1/' | sort | tail -$((HELD + 1)) > "$B/stamps.txt"
  head -1 "$B/stamps.txt" > /dev/null
  newest=$(tail -1 "$B/stamps.txt")
  grep -v "lot-$newest" "$B/all.txt" > "$B/all2.txt"; mv "$B/all2.txt" "$B/all.txt"
  head -$HELD "$B/stamps.txt" | tac > "$B/held-stamps.txt"   # newest first; held-1 = newest of the held
  cp "$B/all.txt" "$B/base.txt"
  n=0
  while read -r st; do
    n=$((n + 1))
    grep "lot-$st" "$B/all.txt" > "$B/held-$n.txt"
    grep -v "lot-$st" "$B/base.txt" > "$B/base2.txt"; mv "$B/base2.txt" "$B/base.txt"
  done < "$B/held-stamps.txt"
  echo "frozen: $(wc -l < "$B/all.txt") files, base $(wc -l < "$B/base.txt"), held $HELD lots"
  for t in riot_matches riot_participants riot_frames riot_events riot_kill_damage riot_teams; do
    echo "$t $(grep -c "^$t/" "$B/base.txt") lots"
  done
  cp "${CARGO_TARGET_DIR:-target}/release/pinkward" "$BIN"
}

stats() { # label logfile
  grep -E "^  transforms:" "$2" | tail -1 | sed "s/^/[$1] /"
  grep -E "Maximum resident|Elapsed \(wall" "$2" | sed "s/^[[:space:]]*/[$1] /"
}

run_transform() { # label
  local label=$1 log="$B/logs/$NAME-$1.log"
  {
    echo "== $label $(date +%T) load: $(cut -d' ' -f1-3 /proc/loadavg)"
    ( cd "$B/work" && PINKWARD_TRACE=1 /usr/bin/time -v "$BIN" -c "$CFG" transform ) 2>&1
    echo "== end $(date +%T) load: $(cut -d' ' -f1-3 /proc/loadavg)"
  } > "$log"
  stats "$NAME $label" "$log"
  echo "[$NAME $label] load $(grep -E '^== (label|[a-z0-9_+]+ )' "$log" | grep -o 'load: .*' | tr '\n' '|')"
}

add_held() { # n
  (cd "$B/frozen/riot" && xargs -a "$B/held-$1.txt" cp -al --parents -t "$D/riot")
}

variant() {
  NAME=$1 MODE=$2 ARR=$3
  D=$B/$NAME CFG=$D/pinkward.toml
  rm -rf "$D"; mkdir -p "$D/riot"
  {
    sed "s|^dir = \"data\"|dir = \"$D\"|" "$B/pinkward.base.toml"
  } > "$CFG"
  [ -n "${MEM:-}" ] && sed -i "s/^memory_limit = \"4GB\"/memory_limit = \"$MEM\"/" "$CFG"
    sed -i "/^memory_limit/a arrival = $([ "$ARR" = 1 ] && echo true || echo false)\ncompact_lots = 0" "$CFG"
  # The collector's `_state_matches` (which lot each match came in): rebuilt here from the frozen lots.
  cat > "$B/work/transforms/_state_matches.sql" <<SQL
SELECT match_id, now()::TIMESTAMP AS collected_at, regexp_extract(filename, '[^/]+\$') AS lot
FROM read_parquet('$B/frozen/riot/riot_matches/*/*.parquet', filename = true, hive_partitioning = false)
SQL
  echo "######## $NAME mode=$MODE arrival=$ARR $(date) load: $(cut -d' ' -f1-3 /proc/loadavg)"
  s=$(date +%s.%N)
  (cd "$B/frozen/riot" && xargs -a "$B/base.txt" cp -al --parents -t "$D/riot")
  if [ "$MODE" = compact ]; then
    s=$(date +%s.%N)
    ( cd "$B/work" && /usr/bin/time -v "$BIN" -c "$CFG" compact --lots-per-file "${PER:-50}" ) > "$B/logs/$NAME-compact.log" 2>&1
    echo "[$NAME] compact: $(echo "$(date +%s.%N) - $s" | bc) s, $(grep -E 'Maximum resident' "$B/logs/$NAME-compact.log" | tr -s ' ')"
  fi
  if true; then
    echo "[$NAME] raw size: $(du -sb "$D/riot" | cut -f1) bytes, $(find "$D/riot" -name '*.parquet' | wc -l) files"
    for t in riot_frames riot_events riot_kill_damage riot_participants; do echo "[$NAME]   $t $(du -sb "$D/riot/$t" | cut -f1) bytes $(find "$D/riot/$t" -name '*.parquet' | wc -l) files"; done
  fi
  rep=1
  while :; do
    run_transform "full$rep"
    echo "[$NAME] db after full: $(du -sb "$D/pinkward.duckdb" | cut -f1) bytes"
    run_transform "nothing$rep-a"; run_transform "nothing$rep-b"
    n=0
    while [ $n -lt $HELD ]; do
      n=$((n + 1)); add_held $n
      run_transform "plus100-$rep-$n"
    done
    rep=$((rep + 1))
    [ $rep -gt $FULL_REPS ] && break
    # a second full pass from scratch: the lots added meanwhile are part of it
    rm -f "$D"/pinkward.duckdb* ; rm -rf "$D/tmp"
  done
  du -sb "$D" | sed "s/^/[$NAME] total dir bytes: /"
  rm -rf "$D" "$B/work/transforms/_state_matches.sql"
  echo "######## $NAME done $(date)"
}

case "${1:-}" in
  setup) setup ;;
  variant) shift; variant "$@" ;;
  *) echo "usage: $0 setup | variant NAME parquet|compact 0|1"; exit 1 ;;
esac
