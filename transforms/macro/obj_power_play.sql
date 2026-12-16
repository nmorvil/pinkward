-- One row per epic objective kill (any type): kills and towers (not plates, not inhibitors) the taking team got in the
-- `power_play_window_s` seconds after it (180 = the baron buff). Truncated if the game ends before.
-- materialized: view
SELECT o.match_key, o.team_id, o.monster_type, o.event_id, o.ts_ms,
       (SELECT count(*) FROM stg_kills k
         WHERE k.match_key = o.match_key AND k.killer_team_id = o.team_id
           AND k.ts_ms > o.ts_ms AND k.ts_ms <= o.ts_ms + 1000 * getvariable('power_play_window_s')) AS kills,
       (SELECT count(*) FROM stg_buildings t
         WHERE t.match_key = o.match_key AND t.type = 'BUILDING_KILL' AND t.building_type = 'TOWER_BUILDING'
           AND t.team_id <> o.team_id
           AND t.ts_ms > o.ts_ms AND t.ts_ms <= o.ts_ms + 1000 * getvariable('power_play_window_s')) AS towers
FROM stg_objectives o
