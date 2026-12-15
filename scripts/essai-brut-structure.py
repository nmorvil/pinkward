# /// script
# dependencies = ["duckdb>=1.2"]
# ///
"""Raw as JSON text vs raw as fully typed columns (structure inferred by DuckDB, no field picked by hand)."""
import os, resource, shutil, sys, time
from pathlib import Path
import duckdb

raw = Path(sys.argv[1] if len(sys.argv) > 1 else "data/raw")
out = Path(os.environ.get("OUT", "essai-structure"))
shutil.rmtree(out, ignore_errors=True); out.mkdir(parents=True)
c = duckdb.connect(config={"preserve_insertion_order": False, "memory_limit": "6GB", "threads": 4})

def size(p): return sum(f.stat().st_size for f in Path(p).rglob("*.parquet"))
mo = 1024 * 1024
for kind in ("match", "timeline"):
    src = f"{raw}/kind={kind}/**/*.parquet"
    t = time.perf_counter()
    struct = c.execute(f"SELECT json_group_structure(body::JSON) FROM (SELECT body FROM read_parquet('{src}') USING SAMPLE 100 ROWS)").fetchone()[0]
    t_struct = time.perf_counter() - t
    t = time.perf_counter()
    (out / kind).mkdir()
    s = struct.replace("'", "''")
    for i, f in enumerate(sorted(Path(raw, f"kind={kind}").rglob("*.parquet"))):
        c.execute(f"""COPY (SELECT key, collected_at, from_json(body, '{s}') AS doc FROM read_parquet('{f}'))
                      TO '{out}/{kind}/{i:03d}.parquet' (FORMAT parquet, COMPRESSION zstd)""")
    t_conv = time.perf_counter() - t
    print(f"{kind:9s} JSON zstd {size(f'{raw}/kind={kind}')/mo:7.1f} Mo   typé zstd {size(out/kind)/mo:7.1f} Mo   (structure {t_struct:.1f} s, conversion {t_conv:.1f} s, {len(struct)//1024} Ko de schéma)")

def bench(label, sql):
    best = 1e9
    for _ in range(3):
        t = time.perf_counter(); n = c.execute(f"SELECT count(*), sum(g) FROM ({sql})").fetchone(); best = min(best, time.perf_counter() - t)
    print(f"  {label:34s} {best:6.2f} s  ({n[0]} lignes)")

print("aplatir les frames (or à chaque minute) :")
bench("depuis le JSON (json_transform)", f"""
  WITH tl AS (SELECT json_transform(body, '{{"info": {{"frames": [{{"participantFrames": "MAP(VARCHAR, STRUCT(totalGold INTEGER))"}}]}}}}') AS t
              FROM read_parquet('{raw}/kind=timeline/**/*.parquet')),
       fr AS (SELECT unnest(t.info.frames) AS f FROM tl)
  SELECT unnest(map_values(f.participantFrames)).totalGold AS g FROM fr""")
bench("depuis le Parquet typé", f"""
  WITH fr AS (SELECT unnest(doc.info.frames) AS f FROM read_parquet('{out}/timeline/*.parquet'))
  SELECT unnest([f.participantFrames."1".totalGold, f.participantFrames."2".totalGold, f.participantFrames."3".totalGold,
                 f.participantFrames."4".totalGold, f.participantFrames."5".totalGold, f.participantFrames."6".totalGold,
                 f.participantFrames."7".totalGold, f.participantFrames."8".totalGold, f.participantFrames."9".totalGold,
                 f.participantFrames."10".totalGold]) AS g FROM fr""")
print("participants (or gagné) :")
bench("depuis le JSON (json_transform)", f"""
  WITH m AS (SELECT json_transform(body, '{{"info": {{"participants": [{{"goldEarned": "INTEGER"}}]}}}}') AS m FROM read_parquet('{raw}/kind=match/**/*.parquet'))
  SELECT unnest(m.info.participants).goldEarned AS g FROM m""")
bench("depuis le Parquet typé", f"SELECT unnest(doc.info.participants).goldEarned AS g FROM read_parquet('{out}/match/*.parquet')")
print(f"mémoire max du processus : {resource.getrusage(resource.RUSAGE_SELF).ru_maxrss // 1024} Mo")
