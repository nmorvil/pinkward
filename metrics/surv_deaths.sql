-- label: Deaths
-- short: DEATHS
-- description: Deaths in the game
-- direction: lower
-- unit: count
-- category: survival
-- featured: true
SELECT player_id, match_key, role, deaths::DOUBLE AS value
FROM surv_player_game
