-- label: Teamfight participation
-- short: TF%
-- description: Share of the game's teamfights the player is involved in
-- label.fr: Participation aux teamfights
-- short.fr: TF%
-- description.fr: Part des teamfights de la partie auxquels le joueur participe
-- direction: higher
-- unit: %
-- category: combat
SELECT player_id, match_key, role, teamfights_in::DOUBLE / teamfights AS value
FROM fight_player_game WHERE teamfights > 0
