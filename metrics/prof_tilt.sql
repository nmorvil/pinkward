-- label: Tilt
-- short: TILT
-- description: Win rate after a loss minus win rate after a win, within a session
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
