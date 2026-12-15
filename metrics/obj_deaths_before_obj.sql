-- label: Deaths before enemy objective
-- short: D PRE-OBJ
-- description: Deaths just before the enemy team took a dragon, grubs, herald or baron
-- label.fr: Morts avant un objectif ennemi
-- short.fr: M PRÉ-OBJ
-- description.fr: Morts juste avant que l'équipe adverse prenne un dragon, des larves, un Héraut ou un Nashor
-- direction: lower
-- unit: count
-- category: objectives
SELECT p.player_id, p.match_key, p.role, count(d.monster_type) AS value
FROM stg_participants p
LEFT JOIN obj_death_offers d ON d.match_key = p.match_key AND d.player_id = p.player_id
GROUP BY ALL
