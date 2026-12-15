-- label: Deaths before enemy objective
-- short: D PRE-OBJ
-- description: Deaths just before the enemy team took a dragon, grubs, herald or baron
-- direction: lower
-- unit: count
-- category: objectives
SELECT p.player_id, p.match_key, p.role, count(d.monster_type) AS value
FROM stg_participants p
LEFT JOIN obj_death_offers d ON d.match_key = p.match_key AND d.player_id = p.player_id
GROUP BY ALL
