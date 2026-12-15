-- One row per level gained (LEVEL_UP, with the new level) or skill point spent (SKILL_LEVEL_UP, with skill_slot 1-4).
-- materialized: view
SELECT
    match_key, event_id, ts_ms, ts_s, phase,
    CASE type WHEN 'LEVEL_UP' THEN 'level' ELSE 'skill' END AS kind,
    level, skill_slot, actor_player_id AS player_id, actor_team_id AS team_id, actor_role AS role
FROM stg_events
WHERE type IN ('LEVEL_UP', 'SKILL_LEVEL_UP') AND actor_player_id IS NOT NULL
