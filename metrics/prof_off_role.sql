-- label: Off-role games
-- short: OFF-ROLE
-- description: Share of games played outside the main role
-- label.fr: Parties hors rôle
-- short.fr: HORS RÔLE
-- description.fr: Part des parties jouées hors du rôle principal
-- direction: none
-- unit: %
-- category: profile
-- grain: player
SELECT player_id, role, avg((game_role IS DISTINCT FROM role)::INTEGER) AS value, count(*) AS games
FROM prof_games
GROUP BY player_id, role
