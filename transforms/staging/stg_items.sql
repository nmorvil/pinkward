-- One row per item event of a player: purchased, sold, destroyed (consumed or combined). Undone purchases are read
-- from the raw events by the one model that needs them (prof_item_events).
-- unique_key: match_key
-- Written as a table, not a view: read by a metric (prof_first_legendary), which cannot read a view built on the raw events.
-- Only the columns something reads: at a million games this table holds half a billion rows.
SELECT
    match_key, ts_ms, ts_s,
    lower(replace(type, 'ITEM_', '')) AS action,
    item_id, actor_player_id AS player_id
FROM stg_events
WHERE type IN ('ITEM_PURCHASED', 'ITEM_SOLD', 'ITEM_DESTROYED') AND actor_player_id IS NOT NULL
