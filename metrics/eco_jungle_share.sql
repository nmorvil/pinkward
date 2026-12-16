-- label: Jungle share
-- short: JNG%
-- description: Jungle CS divided by the team's jungle CS
-- direction: none
-- unit: %
-- category: economy
SELECT player_id, match_key, role, 1.0 * jungle_cs / nullif(sum(jungle_cs) OVER (PARTITION BY match_key, team_id), 0) AS value FROM stg_participants
