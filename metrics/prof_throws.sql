-- label: Throws
-- short: THROWS
-- description: Share of losses among games where the team once led by a large gold margin
-- direction: lower
-- unit: %
-- category: profile
-- grain: player
SELECT player_id, role, avg((NOT win)::INTEGER) AS value, count(*) AS games
FROM prof_games
WHERE max_lead >= getvariable('throw_lead_gold')
GROUP BY player_id, role
