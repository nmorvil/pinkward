-- One row per champion kill. killer_id 0 (or a non-player) means an execution by a turret, minion or monster.
-- unique_key: match_key
-- Written as a table, not a view: read by a dozen models and a metric, and metrics cannot read a view built on the raw events.
SELECT
    e.match_key, e.event_id, e.ts_ms, e.ts_s, e.phase, e.x, e.y,
    e.actor_id AS killer_id, e.actor_player_id AS killer_player_id,
    coalesce(e.actor_team_id, 300 - v.team_id) AS killer_team_id,
    e.victim_id, v.player_id AS victim_player_id, v.team_id AS victim_team_id,
    coalesce(e.assist_ids, []) AS assist_ids,
    len(coalesce(e.assist_ids, [])) AS assist_count,
    e.bounty, e.shutdown_bounty
FROM stg_events e
LEFT JOIN stg_participants v ON v.match_key = e.match_key AND v.participant_id = e.victim_id
WHERE e.type = 'CHAMPION_KILL'
