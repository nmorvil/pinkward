-- label: Lead conversion
-- short: CONV%
-- description: Win rate when the team leads in gold at the lead minute
-- label.fr: Conversion d'avantage
-- short.fr: CONV%
-- description.fr: Taux de victoire quand l'équipe mène à l'or à la minute de référence
-- direction: higher
-- unit: %
-- category: profile
-- featured: true
-- grain: player
SELECT player_id, role, avg(win::INTEGER) AS value, count(*) AS games
FROM prof_games
WHERE lead_at > 0
GROUP BY player_id, role
