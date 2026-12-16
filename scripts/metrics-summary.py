# /// script
# dependencies = ["duckdb>=1.2"]
# ///
# Per-role median of every metric, from data/pinkward.duckdb.
import duckdb
c = duckdb.connect("data/pinkward.duckdb", read_only=True)
rows = c.execute("""
    SELECT v.metric, any_value(c.unit), v.role, median(v.value), count(*)
    FROM metric_values v JOIN metric_catalog c USING (metric)
    WHERE v.role IS NOT NULL GROUP BY ALL ORDER BY 1, 3""").fetchall()
roles = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY"]
by = {}
for m, u, r, med, n in rows: by.setdefault((m, u), {})[r] = (med, n)
print(f"{'metric':34} {'unit':7} " + " ".join(f"{r[:6]:>9}" for r in roles) + "   rows")
for (m, u), d in by.items():
    print(f"{m:34} {u:7} " + " ".join(f"{d.get(r, (float('nan'),))[0]:9.3g}" for r in roles) + f"  {sum(x[1] for x in d.values())}")
