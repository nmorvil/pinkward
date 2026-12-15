-- label: Kill participation (late)
-- short: KP L
-- description: Kills plus assists divided by team kills in the late game phase
-- label.fr: Participation aux kills (fin)
-- short.fr: KP F
-- description.fr: Kills plus assists divisés par les kills de l'équipe en fin de partie
-- direction: higher
-- unit: %
-- category: combat
SELECT player_id, match_key, role, (kills + assists)::DOUBLE / team_kills AS value
FROM fight_player_phase WHERE phase = 'late' AND team_kills > 0
