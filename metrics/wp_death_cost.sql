-- label: Win prob lost per death
-- short: WP/DEATH
-- description: Average win probability the team loses at each of the player's deaths, in points
-- direction: lower
-- unit: pts
-- category: impact
-- featured: true
-- grain: match
SELECT player_id, match_key, p.role, -100 * avg(credit) AS value
FROM wp_credit c JOIN stg_participants p USING (match_key, player_id)
WHERE involvement = 'victim'
GROUP BY player_id, match_key, p.role
