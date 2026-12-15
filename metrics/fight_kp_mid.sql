-- label: Kill participation (mid)
-- short: KP M
-- description: Kills plus assists divided by team kills in the mid game phase
-- label.fr: Participation aux kills (milieu)
-- short.fr: KP M
-- description.fr: Kills plus assists divisés par les kills de l'équipe en milieu de partie
-- direction: higher
-- unit: %
-- category: combat
SELECT player_id, match_key, role, (kills + assists)::DOUBLE / team_kills AS value
FROM fight_player_phase WHERE phase = 'mid' AND team_kills > 0
