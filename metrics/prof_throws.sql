-- label: Throws
-- short: THROWS
-- description: Share of losses among games where the team once led by a large gold margin
-- label.fr: Throws
-- short.fr: THROWS
-- description.fr: Part de défaites parmi les parties où l'équipe a mené d'une grande marge d'or
-- direction: lower
-- unit: %
-- category: profile
-- grain: player
SELECT player_id, role, avg((NOT win)::INTEGER) AS value, count(*) AS games
FROM prof_games
WHERE max_lead >= getvariable('throw_lead_gold')
GROUP BY player_id, role
