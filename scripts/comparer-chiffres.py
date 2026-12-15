# /// script
# dependencies = ["duckdb>=1.2"]
# ///
"""Print row counts of every table and the mean of metric_values per metric.

uv run scripts/comparer-chiffres.py [data_dir]   (riot_* come from the database, or from data/riot if absent)
"""
import sys
from pathlib import Path

import duckdb

data = Path(sys.argv[1] if len(sys.argv) > 1 else "data")
con = duckdb.connect(str(data / "pinkward.duckdb"), read_only=True)
have = {r[0] for r in con.execute("SELECT table_name FROM information_schema.tables WHERE table_schema = 'main'").fetchall()}
RIOT = ["riot_matches", "riot_participants", "riot_teams", "riot_frames", "riot_events", "riot_kill_damage", "riot_league", "riot_accounts"]
for t in RIOT:
    if t in have:
        n = con.execute(f"SELECT count(*) FROM {t}").fetchone()[0]
        c = len(con.execute(f"DESCRIBE {t}").fetchall())
    else:
        files = f"'{data}/riot/{t}/*/*.parquet'"
        n = con.execute(f"SELECT count(*) FROM read_parquet({files}, union_by_name = true, hive_partitioning = false)").fetchone()[0]
        c = len(con.execute(f"DESCRIBE SELECT * FROM read_parquet({files}, union_by_name = true, hive_partitioning = false)").fetchall())
    print(f"{t}\t{n}\t{c} cols")
for t in sorted(have):
    if t.startswith(("stg_", "metric_")) or t == "players":
        print(f"{t}\t{con.execute(f'SELECT count(*) FROM {t}').fetchone()[0]}")
for m, a, n in con.execute("SELECT metric, avg(value)::VARCHAR, count(*) FROM metric_values GROUP BY metric ORDER BY metric").fetchall():
    print(f"avg {m}\t{a}\t{n}")
print("avg metric_player.avg_value", con.execute("SELECT avg(avg_value)::VARCHAR, avg(percentile)::VARCHAR FROM metric_player").fetchone())
