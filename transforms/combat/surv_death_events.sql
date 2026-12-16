-- One row per death with its context: killer and assistant roles, and whether it happened close to a standing turret
-- of the victim's team (within tower_radius_units: the turret range is 775, plus the width of a champion).
-- materialized: view
WITH lost AS (
    SELECT
        match_key, team_id, lane_type, tower_type,
        CASE WHEN tower_type = 'NEXUS_TURRET' AND x > y THEN 1 ELSE 0 END AS tower_slot,
        min(ts_ms) AS lost_ms
    FROM stg_buildings
    WHERE type = 'BUILDING_KILL' AND building_type = 'TOWER_BUILDING'
    GROUP BY ALL
),
near AS (
    SELECT DISTINCT k.match_key, k.event_id
    FROM stg_kills k
    JOIN towers t ON t.team_id = k.victim_team_id
        AND (k.x - t.x) ^ 2 + (k.y - t.y) ^ 2 <= getvariable('tower_radius_units') ^ 2
    LEFT JOIN lost l ON l.match_key = k.match_key AND l.team_id = t.team_id AND l.lane_type = t.lane_type
        AND l.tower_type = t.tower_type AND l.tower_slot = t.tower_slot
    WHERE l.lost_ms IS NULL OR l.lost_ms > k.ts_ms
),
enemy_jungler AS (
    SELECT match_key, team_id, participant_id FROM stg_participants WHERE role = 'JUNGLE'
)
SELECT
    k.match_key, k.event_id, k.ts_s, k.phase, k.victim_player_id AS player_id,
    k.shutdown_bounty,
    k.killer_id > 0 AND k.assist_count = 0 AS solo,
    n.event_id IS NOT NULL AS under_own_tower,
    coalesce(j.participant_id = k.killer_id OR list_contains(k.assist_ids, j.participant_id), false) AS jungler_involved
FROM stg_kills k
LEFT JOIN near n ON n.match_key = k.match_key AND n.event_id = k.event_id
LEFT JOIN enemy_jungler j ON j.match_key = k.match_key AND j.team_id = k.killer_team_id
