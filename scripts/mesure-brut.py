# /// script
# dependencies = ["duckdb>=1.2"]
# ///
"""Compare raw storage: Parquet lots (data/raw) vs one raw.duckdb file.

uv run scripts/mesure-brut.py [data_dir]
"""
import os
import sys
import time
from pathlib import Path

import duckdb

data = Path(sys.argv[1] if len(sys.argv) > 1 else "data")
lots = sorted((data / "raw").rglob("*.parquet"))
if not lots:
    sys.exit(f"aucun lot dans {data}/raw")

parquet_bytes = sum(p.stat().st_size for p in lots)
glob = str(data / "raw" / "**" / "*.parquet")

out = Path(os.environ.get("TMPDIR_MESURE", "mesure"))
out.mkdir(exist_ok=True)
db_path = out / "raw.duckdb"
db_path.unlink(missing_ok=True)

con = duckdb.connect(str(db_path))
con.execute(f"CREATE TABLE raw AS SELECT * FROM read_parquet('{glob}')")
con.execute("CHECKPOINT")
con.close()
duck_bytes = db_path.stat().st_size

mem = duckdb.connect()
counts = dict(mem.execute(f"SELECT kind, count(*) FROM read_parquet('{glob}') GROUP BY kind").fetchall())
json_bytes = mem.execute(f"SELECT sum(strlen(body)) FROM read_parquet('{glob}') WHERE kind = 'timeline'").fetchone()[0]

FRAMES = """
WITH tl AS (
    SELECT key AS match_id, json_transform(body, '{"metadata": {"participants": ["VARCHAR"]}, "info": {"frames": [{"timestamp": "BIGINT", "participantFrames": "MAP(VARCHAR, STRUCT(totalGold INTEGER, xp INTEGER))"}]}}') AS t
    FROM {src} WHERE kind = 'timeline'
), fr AS (SELECT match_id, unnest(t.info.frames) AS f FROM tl)
SELECT match_id, f.timestamp // 60000 AS minute, unnest(map_entries(f.participantFrames)) AS e FROM fr
"""

def timed(con, sql):
    t = time.perf_counter()
    n = con.execute(f"SELECT count(*) FROM ({sql})").fetchone()[0]
    return n, time.perf_counter() - t

n_pq, t_pq = timed(duckdb.connect(config={"preserve_insertion_order": False}), FRAMES.replace("{src}", f"read_parquet('{glob}')"))
n_db, t_db = timed(duckdb.connect(str(db_path), read_only=True, config={"preserve_insertion_order": False}), FRAMES.replace("{src}", "raw"))

tl = counts.get("timeline", 0) or 1
mo = 1024 * 1024
print(f"documents : {counts}")
print(f"timelines JSON brut      : {json_bytes / mo:8.1f} Mo  ({json_bytes / tl / 1024:6.0f} Ko / timeline)")
print(f"Parquet zstd ({len(lots):3d} lots)   : {parquet_bytes / mo:8.1f} Mo  ({parquet_bytes / tl / 1024:6.0f} Ko / partie, tout compris)")
print(f"raw.duckdb               : {duck_bytes / mo:8.1f} Mo  ({duck_bytes / tl / 1024:6.0f} Ko / partie, tout compris)")
print(f"aplatir les frames       : Parquet {t_pq:5.2f} s, DuckDB {t_db:5.2f} s  ({n_pq} lignes)")
assert n_pq == n_db
