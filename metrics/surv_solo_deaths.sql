-- label: Solo deaths
-- short: SOLO D
-- description: Deaths to a single champion with no assist
-- direction: lower
-- unit: count
-- category: survival
SELECT player_id, match_key, role, solo_deaths::DOUBLE AS value
FROM surv_player_game
