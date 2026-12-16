-- Fixed position of each turret, from the median of its destruction positions. Both nexus turrets share the same
-- team, lane and type: they are told apart by tower_slot (1 when x > y, else 0).
SELECT
    team_id, lane_type, tower_type,
    CASE WHEN tower_type = 'NEXUS_TURRET' AND x > y THEN 1 ELSE 0 END AS tower_slot,
    median(x) AS x, median(y) AS y
FROM stg_buildings
WHERE type = 'BUILDING_KILL' AND building_type = 'TOWER_BUILDING' AND tower_type IS NOT NULL
GROUP BY ALL
