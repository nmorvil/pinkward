-- label: Time spent dead
-- short: DEAD%
-- description: Share of the game spent dead
-- direction: lower
-- unit: %
-- category: survival
-- featured: true
SELECT player_id, match_key, role, time_dead_s::DOUBLE / duration_s AS value
FROM surv_player_game WHERE duration_s > 0
