# /// script
# dependencies = ["duckdb>=1.2"]
# ///
# How long a percentile over a time window takes, computed on the fly from metric_values.
import time, duckdb
c = duckdb.connect("data/pinkward.duckdb", read_only=True)
c.execute("SET VARIABLE percentile_min_games = 10")
print(c.execute("SELECT min(game_start), max(game_start) FROM stg_matches").fetchone())
SQL = """
WITH v AS (
    SELECT v.metric, v.puuid, v.role, v.value
    FROM metric_values v JOIN stg_matches m USING (match_id)
    WHERE v.metric IN ({metrics}) AND m.game_start >= (SELECT max(game_start) FROM stg_matches) - INTERVAL 10 DAY
),
agg AS (
    SELECT v.metric, v.puuid, v.role, count(*) AS games, avg(v.value) AS avg_value,
        CASE WHEN any_value(c.higher_is_better) THEN avg(v.value) ELSE -avg(v.value) END AS score
    FROM v JOIN metric_catalog c USING (metric) GROUP BY ALL
),
ref AS (SELECT metric, role, score FROM agg WHERE games >= getvariable('percentile_min_games'))
SELECT a.metric, a.puuid, a.role, a.games, a.avg_value,
    100 * (count(*) FILTER (r.score < a.score) + 0.5 * count(*) FILTER (r.score = a.score)) / nullif(count(r.score), 0) AS percentile
FROM agg a LEFT JOIN ref r USING (metric, role)
WHERE a.puuid IN (SELECT puuid FROM players)
GROUP BY ALL
"""
for label, metrics in [("WPA/min only", "'wp_wpa_per_min'"), ("all 76 metrics", "SELECT metric FROM metric_catalog")]:
    for _ in range(3):
        t = time.time(); rows = c.execute(SQL.format(metrics=metrics)).fetchall()
        print(f"{label}: {len(rows)} rows, {1000*(time.time()-t):.0f} ms")
