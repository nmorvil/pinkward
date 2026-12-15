-- label: Multi-kills
-- short: MULTI
-- description: Double, triple, quadra and penta kills in the game
-- direction: higher
-- unit: count
-- category: combat
SELECT player_id, match_key, role, multikills::DOUBLE AS value
FROM fight_player_game
