# /// script
# dependencies = ["duckdb>=1.2"]
# ///
"""Usage: macro-check.py ["SQL"]  (no arg: summary of obj_/vis_ metrics by role)"""
import sys, glob, os, tomllib
import duckdb
c = duckdb.connect("data/pinkward.duckdb", read_only=True)
c.sql("SET threads=2")
for k, v in tomllib.load(open("pinkward.toml", "rb"))["params"].items():
    c.sql(f"SET VARIABLE {k} = {v}")
if len(sys.argv) > 1:
    c.sql(sys.argv[1]).show(max_rows=60, max_width=250)
    sys.exit()
for f in sorted(glob.glob("metrics/obj_*.sql") + glob.glob("metrics/vis_*.sql")):
    name = os.path.basename(f)[:-4]
    sql = open(f).read()
    print("==", name, [l for l in sql.splitlines() if l.startswith("-- unit")])
    c.sql(f"""SELECT role, count(*) n, round(avg(value),3) mean, round(median(value),3) med,
      round(min(value),3) mn, round(max(value),3) mx FROM ({sql}) GROUP BY role ORDER BY role""").show(max_width=200)
