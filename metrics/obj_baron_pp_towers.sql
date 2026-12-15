-- label: Towers after baron
-- short: BARON T
-- description: Enemy towers the team took in the power-play window after each baron (average per baron)
-- direction: higher
-- unit: count
-- category: objectives
SELECT p.player_id, p.match_key, p.role, avg(b.towers) AS value
FROM stg_participants p
JOIN obj_power_play b ON b.match_key = p.match_key AND b.team_id = p.team_id
WHERE b.monster_type = 'BARON_NASHOR'
GROUP BY ALL
