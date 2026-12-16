-- label: Teamfight survival
-- short: TF SURV
-- description: Share of the teamfights the player is in where they do not die
-- direction: higher
-- unit: %
-- category: combat
SELECT player_id, match_key, role, teamfights_survived::DOUBLE / teamfights_in AS value
FROM fight_player_game WHERE teamfights_in > 0
