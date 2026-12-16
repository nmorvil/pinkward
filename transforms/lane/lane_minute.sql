-- One row per player and exact minute (frame value at mm:00), for games that lasted at least that minute, at the minutes
-- of [params] lane_minutes only: every minute of every game was 300 million rows at a million games, for three metrics.
-- A metric at another minute adds it there (`pinkward check` says so).
-- cs, xp, gold are the frame counters. ka = kills + assists before that minute, from the kill events.
-- lane_key is bot and support together (DUO), every other role is its own lane.
-- unique_key: match_key
-- keeps: minute in lane_minutes
-- Written as a table, not a view: read by three metrics, which cannot read a view built on the raw frames, and by lane_minute_diff.
-- ka counts the kills involving the player before mm:00 in the list of their kill times (a few dozen per game): a
-- running sum over the minutes was a window sorting every frame row (its slowest part).
WITH involved AS (
    SELECT match_key, killer_player_id AS player_id, ts_ms FROM stg_kills WHERE killer_player_id IS NOT NULL
    UNION ALL
    SELECT k.match_key, p.player_id, k.ts_ms
    FROM (SELECT match_key, ts_ms, unnest(assist_ids) AS participant_id FROM stg_kills) k
    JOIN stg_participants p ON p.match_key = k.match_key AND p.participant_id = k.participant_id
),
kill_times AS (
    SELECT match_key, player_id, list(ts_ms) AS ts
    FROM involved
    GROUP BY ALL
)
SELECT
    f.match_key, f.minute, f.player_id, f.team_id, f.role,
    CASE WHEN f.role IN ('BOTTOM', 'UTILITY') THEN 'DUO' ELSE f.role END AS lane_key,
    f.cs, f.xp, f.total_gold AS gold,
    coalesce(len(list_filter(k.ts, lambda t: t < f.minute * 60000)), 0) AS ka
FROM stg_frames f
LEFT JOIN kill_times k ON k.match_key = f.match_key AND k.player_id = f.player_id
WHERE f.role IS NOT NULL AND f.minute * 60 <= f.duration_s AND list_contains(getvariable('lane_minutes'), f.minute)
