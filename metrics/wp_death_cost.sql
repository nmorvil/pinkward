-- label: Win prob lost per death
-- short: WP/DEATH
-- description: Average win probability the team loses at each of the player's deaths, in points
-- direction: lower
-- unit: pts
-- category: impact
-- featured: true
-- grain: match
SELECT player_id, match_key, p.role, -100 * g.death_credit / g.deaths AS value
FROM wp_player_game g JOIN stg_participants p USING (match_key, player_id)
WHERE g.deaths > 0
