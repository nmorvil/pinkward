-- label: Kill participation (early)
-- short: KP E
-- description: Kills plus assists divided by team kills in the early game phase
-- label.fr: Participation aux kills (début)
-- short.fr: KP D
-- description.fr: Kills plus assists divisés par les kills de l'équipe en début de partie
-- direction: higher
-- unit: %
-- category: combat
SELECT player_id, match_key, role, (kills + assists)::DOUBLE / team_kills AS value
FROM fight_player_phase WHERE phase = 'early' AND team_kills > 0
