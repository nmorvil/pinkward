-- label: Shutdown gold taken
-- short: SHUT TAKEN
-- description: Shutdown bounty gold collected by the player's kills
-- direction: higher
-- unit: gold
-- category: survival
SELECT player_id, match_key, role, bounty_taken::DOUBLE AS value
FROM surv_player_game
