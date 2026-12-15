# /// script
# dependencies = ["duckdb>=1.2"]
# ///
# Time a model's SELECT alone on data/pinkward.duckdb: uv run scripts/time-model.py transforms/x/y.sql
import sys, time, tomllib, duckdb
c = duckdb.connect("data/pinkward.duckdb", read_only=True)
for k, v in tomllib.load(open("pinkward.toml", "rb"))["params"].items():
    c.execute(f"SET VARIABLE {k} = {v!r}")
sql = open(sys.argv[1]).read()
for _ in range(3):
    t = time.time(); n = c.execute(f"SELECT count(*) FROM ({sql})").fetchone()[0]; print(f"{n} rows {1000*(time.time()-t):.0f} ms")
