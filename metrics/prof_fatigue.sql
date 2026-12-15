-- label: Fatigue
-- short: FATIGUE
-- description: Deaths per game late in a session minus early in a session
-- label.fr: Fatigue
-- short.fr: FATIGUE
-- description.fr: Morts par partie en fin de session moins en début de session
-- direction: lower
-- unit: deaths
-- category: profile
-- grain: player
SELECT player_id, role,
    avg(deaths) FILTER (session_game_no >= getvariable('fatigue_from_game'))
        - avg(deaths) FILTER (session_game_no < getvariable('fatigue_from_game')) AS value,
    count(*) AS games
FROM prof_games
GROUP BY player_id, role
