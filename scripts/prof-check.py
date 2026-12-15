# /// script
# dependencies = ["duckdb>=1.2"]
# ///
import duckdb
c = duckdb.connect("data/pinkward.duckdb", read_only=True)
# per-role stats over every player-level value (all players with >= 10 games)
print(c.sql("""SELECT metric, role, count(*) n, round(avg(value),3) mean, round(median(value),3) med, round(min(value),3) mn, round(max(value),3) mx
FROM metric_profile WHERE games >= 10 GROUP BY ALL ORDER BY metric, role"""))
print(c.sql("""SELECT metric, role, count(*) n, round(avg(value),2) mean, round(median(value),2) med, round(min(value),2) mn, round(max(value),2) mx
FROM metric_values WHERE metric LIKE 'prof_%' GROUP BY ALL ORDER BY metric, role"""))
print(c.sql("""SELECT metric, count(*) n, round(avg(games),1) g FROM metric_profile GROUP BY 1 ORDER BY 1"""))
