-- label: Kills after baron
-- short: BARON K
-- description: Team kills in the power-play window after each baron it took (average per baron)
-- label.fr: Kills après Nashor
-- short.fr: NASHOR K
-- description.fr: Kills de l'équipe dans la fenêtre de power play qui suit chaque Nashor pris (moyenne par Nashor)
-- direction: higher
-- unit: count
-- category: objectives
SELECT p.player_id, p.match_key, p.role, avg(b.kills) AS value
FROM stg_participants p
JOIN obj_power_play b ON b.match_key = p.match_key AND b.team_id = p.team_id
WHERE b.monster_type = 'BARON_NASHOR'
GROUP BY ALL
