-- label: Tilt
-- short: TILT
-- description: Win rate after a loss minus win rate after a win, within a session
-- label.fr: Tilt
-- short.fr: TILT
-- description.fr: Taux de victoire après une défaite moins taux de victoire après une victoire, au sein d'une session
-- direction: higher
-- unit: %
-- category: profile
-- featured: true
-- grain: player
SELECT player_id, role,
    avg(win::INTEGER) FILTER (NOT prev_win) - avg(win::INTEGER) FILTER (prev_win) AS value,
    count(*) FILTER (prev_win IS NOT NULL) AS games
FROM prof_games
GROUP BY player_id, role
