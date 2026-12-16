-- One row per champion kill with the id of the fight it belongs to. A kill starts a new fight when it comes more than fight_gap_s seconds after the
-- previous kill of the match, or farther than fight_gap_units from it.
-- materialized: view
WITH ordered AS (
    SELECT
        k.*,
        lag(ts_ms) OVER w AS prev_ts_ms,
        lag(x) OVER w AS prev_x,
        lag(y) OVER w AS prev_y
    FROM stg_kills k
    WINDOW w AS (PARTITION BY match_key ORDER BY ts_ms, event_id)
)
SELECT
    * EXCLUDE (prev_ts_ms, prev_x, prev_y),
    sum(CASE
        WHEN prev_ts_ms IS NULL THEN 1
        WHEN ts_ms - prev_ts_ms > 1000 * getvariable('fight_gap_s') THEN 1
        WHEN sqrt((x - prev_x) ^ 2 + (y - prev_y) ^ 2) > getvariable('fight_gap_units') THEN 1
        ELSE 0
    END) OVER (PARTITION BY match_key ORDER BY ts_ms, event_id) AS fight_id
FROM ordered
