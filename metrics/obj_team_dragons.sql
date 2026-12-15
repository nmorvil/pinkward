-- label: Team dragons
-- short: DRAGONS
-- description: Dragons taken by his team in the game
-- label.fr: Dragons de l'équipe
-- short.fr: DRAGONS
-- description.fr: Dragons pris par son équipe dans la partie
-- direction: higher
-- unit: count
-- category: objectives
SELECT p.player_id, p.match_key, p.role, count(o.match_key) AS value
FROM stg_participants p
LEFT JOIN stg_objectives o
       ON o.match_key = p.match_key AND o.team_id = p.team_id AND o.monster_type = 'DRAGON'
GROUP BY p.player_id, p.match_key, p.role
