# /// script
# dependencies = ["duckdb>=1.2"]
# ///
import duckdb
c = duckdb.connect()
for t in ["riot_participants", "riot_frames", "riot_events", "riot_teams"]:
    cols = c.execute(f"DESCRIBE SELECT * FROM read_parquet('data/riot/{t}/**/*.parquet', union_by_name=true)").fetchall()
    print(f"\n## {t} ({len(cols)})\n" + " ".join(r[0] for r in cols))
print("\n## event types")
for r in c.execute("SELECT type, count(*) FROM read_parquet('data/riot/riot_events/**/*.parquet', union_by_name=true) GROUP BY 1 ORDER BY 2 DESC").fetchall(): print(r)
print(c.execute("SELECT count(*) FROM read_parquet('data/riot/riot_matches/**/*.parquet', union_by_name=true)").fetchall())
