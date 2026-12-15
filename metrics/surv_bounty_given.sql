-- label: Shutdown gold given
-- short: SHUT GIVEN
-- description: Shutdown bounty gold given to the enemy by the player's deaths
-- direction: lower
-- unit: gold
-- category: survival
SELECT player_id, match_key, role, bounty_given::DOUBLE AS value
FROM surv_player_game
