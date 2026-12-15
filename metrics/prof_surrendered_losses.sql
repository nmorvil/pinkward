-- label: Surrendered losses
-- short: FF LOSS
-- description: Share of games lost by surrender
-- label.fr: Défaites par abandon
-- short.fr: FF PERDUS
-- description.fr: Part des parties perdues par abandon (ff)
-- direction: none
-- unit: %
-- category: profile
-- grain: player
SELECT player_id, role, avg((ended_in_surrender AND NOT win)::INTEGER) AS value, count(*) AS games
FROM prof_games
GROUP BY player_id, role
