-- label: Deaths under own turret
-- short: TWR D
-- description: Deaths close to a standing turret of the player's team (dives)
-- direction: lower
-- unit: count
-- category: survival
SELECT player_id, match_key, role, tower_deaths::DOUBLE AS value
FROM surv_player_game
