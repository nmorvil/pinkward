-- One row per item event of a player: purchased, sold, destroyed (consumed or combined), undo.
-- unique_key: match_key
-- Written as a table, not a view: read by a metric (prof_first_legendary), which cannot read a view built on the raw events.
SELECT
    match_key, event_id, ts_ms, ts_s, phase,
    lower(replace(type, 'ITEM_', '')) AS action,
    item_id, actor_player_id AS player_id, actor_team_id AS team_id
FROM stg_events
WHERE type IN ('ITEM_PURCHASED', 'ITEM_SOLD', 'ITEM_DESTROYED', 'ITEM_UNDO') AND actor_player_id IS NOT NULL
