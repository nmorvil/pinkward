# /// script
# dependencies = ["duckdb>=1.2"]
# ///
import duckdb
c = duckdb.connect("data/pinkward.duckdb", read_only=True)
print(c.sql("""SELECT p.riot_id, mp.role, mp.games, round(mp.avg_value) AS gd15, mp.percentile, mp.reference_players AS ref
FROM metric_player mp JOIN players p USING (puuid)
WHERE metric = 'gold_diff_15' AND mp.role = p.main_role ORDER BY percentile DESC"""))
