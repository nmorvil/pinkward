-- label: Duel win rate
-- short: DUEL WR
-- description: Share of the player's decided duels that their team won
-- direction: higher
-- unit: %
-- category: combat
SELECT player_id, match_key, role, duels_won::DOUBLE / duels_decided AS value
FROM fight_player_game WHERE duels_decided > 0
