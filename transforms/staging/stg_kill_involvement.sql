-- One row per player involved in a champion kill: 'killer', 'assist' (same team as the killer) or 'victim'.
-- materialized: view
-- The involved participants are unnested from each kill with its columns: joining them back to the kills on
-- (match_key, event_id) built a hash table of every kill.
WITH rows AS (
    SELECT match_key, event_id, ts_ms, ts_s, phase, x, y,
        unnest(list_concat(
            CASE WHEN killer_player_id IS NOT NULL THEN [{'involvement': 'killer', 'participant_id': killer_id}] ELSE [] END,
            list_transform(assist_ids, lambda a: {'involvement': 'assist', 'participant_id': a}),
            [{'involvement': 'victim', 'participant_id': victim_id}]
        ), recursive := true)
    FROM stg_kills
)
SELECT r.match_key, r.event_id, r.ts_ms, r.ts_s, r.phase, r.x, r.y,
    r.involvement, r.participant_id, p.player_id, p.team_id, p.role
FROM rows r
JOIN stg_participants p ON p.match_key = r.match_key AND p.participant_id = r.participant_id
