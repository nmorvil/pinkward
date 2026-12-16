-- category: combat
-- featured: true
-- label: Kill participation
-- short: KP
-- description: (Kills + assists) divided by the team's kills
-- direction: higher
-- unit: %
SELECT
    player_id, match_key, role,
    1.0 * (kills + assists) / nullif(sum(kills) OVER (PARTITION BY match_key, team_id), 0) AS value
FROM stg_participants
