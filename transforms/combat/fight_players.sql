-- One row per player involved in a fight (killer, assistant or victim of at least one of its kills).
-- materialized: view
SELECT
    f.match_key, f.fight_id, i.player_id, i.team_id, i.role,
    bool_or(i.involvement = 'victim') AS died
FROM fight_kills f
JOIN stg_kill_involvement i ON i.match_key = f.match_key AND i.event_id = f.event_id
GROUP BY f.match_key, f.fight_id, i.player_id, i.team_id, i.role
