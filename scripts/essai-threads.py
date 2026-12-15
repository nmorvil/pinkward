# /// script
# dependencies = ["duckdb>=1.2"]
# ///
import sys, time, duckdb
raw = sys.argv[1]
Q = f"""SELECT count(*) FROM (
  WITH tl AS (SELECT json_transform(body, '{{"info": {{"frames": [{{"participantFrames": "MAP(VARCHAR, STRUCT(totalGold INTEGER, xp INTEGER))"}}]}}}}') AS t
              FROM read_parquet('{raw}/kind=timeline/**/*.parquet'))
  , fr AS (SELECT unnest(t.info.frames) AS f FROM tl)
  SELECT unnest(map_values(f.participantFrames)) FROM fr)"""
for threads in (16, 8, 4, 2):
    c = duckdb.connect(config={"memory_limit": "4GB", "threads": threads, "preserve_insertion_order": False})
    t = time.perf_counter()
    try:
        n = c.execute(Q).fetchone()[0]
        print(f"{threads:2d} cœurs : {time.perf_counter()-t:6.1f} s, {n} lignes")
    except duckdb.OutOfMemoryException:
        print(f"{threads:2d} cœurs : mémoire saturée après {time.perf_counter()-t:.1f} s")
