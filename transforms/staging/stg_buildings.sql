-- One row per destroyed building or turret plate. team_id is the team that OWNED the building.
-- unique_key: match_key
-- Written as a table, not a view: read by five models and two metrics (see stg_kills).
SELECT
    match_key, event_id, type, ts_ms, ts_s, phase, x, y,
    team_id, building_type, tower_type, lane_type,
    actor_id AS killer_id, actor_player_id AS killer_player_id,
    coalesce(assist_ids, []) AS assist_ids
FROM stg_events
WHERE type IN ('BUILDING_KILL', 'TURRET_PLATE_DESTROYED')
