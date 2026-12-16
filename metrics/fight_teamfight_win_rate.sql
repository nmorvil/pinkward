-- label: Teamfight win rate
-- short: TF WR
-- description: Share of decided teamfights the player is in that their team won
-- direction: higher
-- unit: %
-- category: combat
SELECT player_id, match_key, role, teamfights_won::DOUBLE / teamfights_decided AS value
FROM fight_player_game WHERE teamfights_decided > 0
