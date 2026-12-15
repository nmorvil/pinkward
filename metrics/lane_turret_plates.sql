-- label: Turret plates
-- short: PLATES
-- description: Turret plates destroyed by the player (the game records no assists on plates)
-- label.fr: Plaques de tourelle
-- short.fr: PLAQUES
-- description.fr: Plaques de tourelle détruites par le joueur (le jeu n'enregistre pas d'assists sur les plaques)
-- direction: higher
-- unit: count
-- category: lane
SELECT p.player_id, p.match_key, p.role, count(b.event_id) AS value
FROM stg_participants p
LEFT JOIN stg_buildings b
    ON b.match_key = p.match_key AND b.killer_id = p.participant_id AND b.type = 'TURRET_PLATE_DESTROYED'
GROUP BY p.player_id, p.match_key, p.role
