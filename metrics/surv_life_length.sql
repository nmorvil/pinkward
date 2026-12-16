-- label: Average time alive
-- short: LIFE
-- description: Time alive (game length minus time dead) divided by deaths plus one
-- direction: higher
-- unit: s
-- category: survival
SELECT player_id, match_key, role, (duration_s - time_dead_s)::DOUBLE / (deaths + 1) AS value
FROM surv_player_game
