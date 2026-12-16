-- label: Turret damage /min
-- short: TWR DPM
-- description: Damage dealt to turrets per minute
-- direction: higher
-- unit: /min
-- category: objectives
-- featured: true
SELECT player_id, match_key, role, damage_to_turrets / (duration_s / 60.0) AS value
FROM stg_participants
WHERE duration_s > 0
