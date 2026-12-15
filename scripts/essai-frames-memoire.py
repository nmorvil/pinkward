# /// script
# dependencies = ["duckdb>=1.2"]
# ///
import sys, time, glob, duckdb
lot = sorted(glob.glob(f"{sys.argv[1]}/kind=timeline/**/*.parquet", recursive=True))[0]
R = f"read_parquet('{lot}')"
V = {
 "A actuelle (json_keys)": f"""WITH fr AS (SELECT key, unnest(from_json(body::JSON -> '$.info.frames', '["JSON"]')) AS f,
        unnest(range(json_array_length(body::JSON -> '$.info.frames')::BIGINT)) AS minute FROM {R})
   SELECT count(*) FROM (SELECT fr.f -> 'participantFrames' -> k AS j FROM fr, unnest(json_keys(fr.f -> 'participantFrames')) AS u(k))""",
 "B frames seules": f"""SELECT count(*) FROM (SELECT unnest(from_json(body::JSON -> '$.info.frames', '["JSON"]')) AS f FROM {R})""",
 "C frames sans événements": f"""SELECT count(*) FROM (SELECT unnest(json_extract(body, '$.info.frames[*].participantFrames')) AS pf FROM {R})""",
 "D clés 1..10": f"""WITH pf AS (SELECT key, unnest(json_extract(body, '$.info.frames[*].participantFrames')) AS pf FROM {R})
   SELECT count(*) FROM (SELECT pf -> (k::VARCHAR) AS j FROM pf, range(1, 11) AS u(k))""",
}
for name, q in V.items():
    for threads in (4, 1):
        c = duckdb.connect(config={"memory_limit": "3700MB", "threads": threads, "preserve_insertion_order": False})
        t = time.perf_counter()
        try:
            n = c.execute(q).fetchone()[0]
            print(f"{name:28s} {threads} cœur(s) : {time.perf_counter()-t:5.2f} s, {n} lignes")
        except duckdb.OutOfMemoryException:
            print(f"{name:28s} {threads} cœur(s) : mémoire saturée")
