# /// script
# dependencies = ["duckdb>=1.2"]
# ///
"""JSON raw vs flat typed tables (one row per player per minute), same data, same query."""
import shutil, sys, time
from pathlib import Path
import duckdb

raw, db = sys.argv[1], sys.argv[2]
out = Path.home() / "tmp" / "essai-plat"
shutil.rmtree(out, ignore_errors=True); out.mkdir(parents=True)
c = duckdb.connect(config={"memory_limit": "6GB", "threads": 4, "preserve_insertion_order": False})
c.execute(f"ATTACH '{db}' AS p (READ_ONLY)")
c.execute(f"COPY (SELECT * FROM p.stg_frames ORDER BY match_id, participant_id, minute) TO '{out}/frames.parquet' (FORMAT parquet, COMPRESSION zstd)")
c.execute(f"COPY (SELECT * FROM p.stg_participants ORDER BY match_id, participant_id) TO '{out}/participants.parquet' (FORMAT parquet, COMPRESSION zstd)")
mo = 1024 * 1024
size = lambda p: sum(f.stat().st_size for f in Path(p).rglob("*.parquet"))
print(f"timelines JSON zstd      : {size(f'{raw}/kind=timeline') / mo:6.1f} Mo")
print(f"frames plates (Parquet)  : {(out / 'frames.parquet').stat().st_size / mo:6.1f} Mo  ({c.execute(f'SELECT count(*) FROM read_parquet(chr(39)||$$' + str(out) + '/frames.parquet$$||chr(39))').fetchone() if False else ''})")
print(f"matches JSON zstd        : {size(f'{raw}/kind=match') / mo:6.1f} Mo")
print(f"participants plats       : {(out / 'participants.parquet').stat().st_size / mo:6.1f} Mo")

def bench(label, sql):
    best = 1e9
    for _ in range(3):
        t = time.perf_counter(); r = c.execute(sql).fetchone(); best = min(best, time.perf_counter() - t)
    print(f"  {label:28s} {best * 1000:8.1f} ms   {r}")

print("or moyen par minute (412 550 lignes) :")
bench("depuis le JSON", f"""
  WITH tl AS (SELECT json_transform(body, '{{"info": {{"frames": [{{"participantFrames": "MAP(VARCHAR, STRUCT(totalGold INTEGER))"}}]}}}}') AS t
              FROM read_parquet('{raw}/kind=timeline/**/*.parquet')),
       fr AS (SELECT unnest(t.info.frames) AS f FROM tl)
  SELECT count(*), round(avg(g)) FROM (SELECT unnest(map_values(f.participantFrames)).totalGold AS g FROM fr)""")
bench("depuis le Parquet plat", f"SELECT count(*), round(avg(total_gold)) FROM read_parquet('{out}/frames.parquet')")
bench("depuis la table DuckDB", "SELECT count(*), round(avg(total_gold)) FROM p.stg_frames")
shutil.rmtree(out)
