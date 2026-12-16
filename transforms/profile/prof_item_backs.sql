-- Shop visits ("backs") of a player: shop events less than `back_gap_s` apart belong to the same visit.
-- back_no 0 is the starting purchases (visit starting before `start_buys_s`); the others are numbered in order.
-- materialized: view
WITH e AS (
    SELECT match_key, player_id, ts_s, gold_spent,
        -- a new visit starts at the first event, or when the gap to the previous one is longer than back_gap_s
        sum(CASE WHEN since_prev IS NULL OR since_prev > getvariable('back_gap_s') THEN 1 ELSE 0 END)
            OVER (PARTITION BY match_key, player_id ORDER BY ts_ms ROWS UNBOUNDED PRECEDING) AS visit
    FROM (
        SELECT *, ts_s - lag(ts_s) OVER (PARTITION BY match_key, player_id ORDER BY ts_ms) AS since_prev
        FROM prof_item_events
    )
),
v AS (
    SELECT match_key, player_id, visit, min(ts_s) AS start_s, sum(gold_spent) AS gold_spent
    FROM e GROUP BY ALL
)
-- visits are numbered in time order, so visit is the rank of the visit: the starting purchases come first
SELECT
    match_key, player_id, start_s, gold_spent,
    CASE WHEN start_s < getvariable('start_buys_s') THEN 0
         ELSE visit - sum(CASE WHEN start_s < getvariable('start_buys_s') THEN 1 ELSE 0 END) OVER (PARTITION BY match_key, player_id) END AS back_no
FROM v
