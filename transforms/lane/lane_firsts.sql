-- One row per player and level of [params] lane_levels: the first time the level was reached. A metric on another
-- level adds it there (`pinkward check` says so).
-- ts_s = the event time in seconds.
-- lane_ts_s = first time for the player's lane (earliest member of the duo for the bot lane), opp_lane_ts_s = same for the opposing lane.
-- unique_key: match_key
-- keeps: level in lane_levels
-- Written as a table, not a view: read by three metrics, which cannot read a view built on the raw events.
-- The first time of each lane and team is a grouping joined back, not a window: a window sorted every row with its
-- columns (a third less time).
WITH firsts AS MATERIALIZED (
    SELECT match_key, player_id, level, team_id, role,
        CASE WHEN role IN ('BOTTOM', 'UTILITY') THEN 'DUO' ELSE role END AS lane_key,
        min(ts_s) AS ts_s
    FROM stg_levels
    WHERE kind = 'level' AND role IS NOT NULL AND list_contains(getvariable('lane_levels'), level)
    GROUP BY match_key, player_id, level, team_id, role
),
lanes AS (
    SELECT match_key, level, lane_key,
        min(ts_s) FILTER (team_id = 100) AS ts_100,
        min(ts_s) FILTER (team_id = 200) AS ts_200
    FROM firsts
    GROUP BY match_key, level, lane_key
)
SELECT
    p.match_key, p.player_id, p.role, p.level, p.ts_s,
    CASE p.team_id WHEN 100 THEN l.ts_100 ELSE l.ts_200 END AS lane_ts_s,
    CASE p.team_id WHEN 100 THEN l.ts_200 ELSE l.ts_100 END AS opp_lane_ts_s
FROM firsts p
JOIN lanes l ON l.match_key = p.match_key AND l.level = p.level AND l.lane_key = p.lane_key
