-- One row per ward placed ('placed', by its creator) or destroyed ('killed', by its killer). Riot gives no ward position.
-- unique_key: match_key
-- Written as a table, not a view: read by a metric (vis_blue_trinket_time), which cannot read a view built on the raw events.
SELECT
    match_key, event_id, ts_ms, ts_s, phase,
    CASE type WHEN 'WARD_PLACED' THEN 'placed' ELSE 'killed' END AS action,
    ward_type, actor_player_id AS player_id, actor_team_id AS team_id
FROM stg_events
WHERE type IN ('WARD_PLACED', 'WARD_KILL') AND actor_player_id IS NOT NULL
