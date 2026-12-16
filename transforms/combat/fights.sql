-- One row per fight. type: duel (below fight_skirmish_min_players), skirmish, or teamfight (fight_teamfight_min_players or more).
-- winner_team is the team with the most kills in the fight, NULL on a tie.
-- materialized: view
WITH k AS (
    SELECT
        match_key, fight_id, min(ts_s) AS start_s, max(ts_s) AS end_s, count(*) AS kills,
        count(*) FILTER (killer_team_id = 100) AS kills_100,
        count(*) FILTER (killer_team_id = 200) AS kills_200
    FROM fight_kills
    GROUP BY match_key, fight_id
),
p AS (
    SELECT match_key, fight_id, count(*) AS players
    FROM fight_players
    GROUP BY match_key, fight_id
)
SELECT
    k.*, p.players,
    CASE WHEN p.players >= getvariable('fight_teamfight_min_players') THEN 'teamfight'
         WHEN p.players >= getvariable('fight_skirmish_min_players') THEN 'skirmish' ELSE 'duel' END AS type,
    CASE WHEN kills_100 > kills_200 THEN 100 WHEN kills_200 > kills_100 THEN 200 END AS winner_team
FROM k
JOIN p USING (match_key, fight_id)
