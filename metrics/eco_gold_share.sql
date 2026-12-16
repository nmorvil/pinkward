-- label: Gold share
-- short: GOLD%
-- description: Gold earned divided by the team's gold earned
-- direction: higher
-- unit: %
-- category: economy
-- featured: true
SELECT player_id, match_key, role, 1.0 * gold_earned / nullif(sum(gold_earned) OVER (PARTITION BY match_key, team_id), 0) AS value FROM stg_participants
