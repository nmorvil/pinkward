-- label: Comeback rate
-- short: COMEBACK
-- description: Win rate when the team trails in gold at the lead minute
-- label.fr: Taux de remontada
-- short.fr: REMONTADA
-- description.fr: Taux de victoire quand l'équipe est menée à l'or à la minute de référence
-- direction: higher
-- unit: %
-- category: profile
-- grain: player
SELECT player_id, role, avg(win::INTEGER) AS value, count(*) AS games
FROM prof_games
WHERE lead_at < 0
GROUP BY player_id, role
