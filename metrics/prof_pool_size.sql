-- label: Champion pool size
-- short: POOL
-- description: Champions needed to cover most of the player's games
-- direction: none
-- unit: count
-- category: profile
-- grain: player
SELECT player_id, role, min(rank) AS value, any_value(total_games) AS games
FROM prof_champion_pool
WHERE cum_games >= getvariable('pool_share') * total_games - 1e-9
GROUP BY player_id, role
