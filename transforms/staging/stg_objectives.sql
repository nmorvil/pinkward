-- One row per epic monster kill (dragon, grubs = HORDE, herald, baron, atakhan…), with the team that took it.
-- unique_key: match_key
-- Written as a table, not a view: read by five models and three metrics (see stg_kills).
SELECT
    match_key, event_id, ts_ms, ts_s, phase, x, y,
    monster_type, monster_sub_type,
    killer_team_id AS team_id,
    actor_id AS killer_id, actor_player_id AS killer_player_id,
    coalesce(assist_ids, []) AS assist_ids
FROM stg_events
WHERE type = 'ELITE_MONSTER_KILL'
