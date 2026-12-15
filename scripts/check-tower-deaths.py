# /// script
# dependencies = ["duckdb>=1.2"]
# ///
import duckdb
c = duckdb.connect("data/pinkward.duckdb", read_only=True)
print(c.execute("SELECT count(*), sum(under_own_tower::INT), sum(solo::INT), sum(jungler_involved::INT) FROM surv_death_events").fetchall())
