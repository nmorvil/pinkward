-- label: Team ward share
-- short: WARD%
-- description: Share of his team's wards placed by him
-- direction: higher
-- unit: %
-- category: vision
SELECT player_id, match_key, role, sum(placed) / sum(sum(placed)) OVER (PARTITION BY match_key, team_id) AS value
FROM vis_wards_by_phase
GROUP BY player_id, match_key, role, team_id
QUALIFY sum(sum(placed)) OVER (PARTITION BY match_key, team_id) > 0
