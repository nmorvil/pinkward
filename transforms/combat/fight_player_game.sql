-- One row per player and match: fight statistics, from the fights model and the raw multi-kill counters.
-- A tie (no winner) is left out of the decided counts.
-- unique_key: match_key
WITH f AS MATERIALIZED (SELECT * FROM fights),
tf AS (
    SELECT match_key, count(*) AS teamfights FROM f WHERE type = 'teamfight' GROUP BY match_key
),
mine AS (
    SELECT
        fp.match_key, fp.player_id,
        count(*) FILTER (f.type = 'teamfight') AS teamfights_in,
        count(*) FILTER (f.type = 'teamfight' AND f.winner_team IS NOT NULL) AS teamfights_decided,
        count(*) FILTER (f.type = 'teamfight' AND fp.team_id = f.winner_team) AS teamfights_won,
        count(*) FILTER (f.type = 'teamfight' AND NOT fp.died) AS teamfights_survived,
        count(*) FILTER (f.type = 'duel' AND f.winner_team IS NOT NULL) AS duels_decided,
        count(*) FILTER (f.type = 'duel' AND fp.team_id = f.winner_team) AS duels_won
    FROM fight_players fp
    JOIN f USING (match_key, fight_id)
    GROUP BY ALL
)
SELECT
    p.match_key, p.player_id, p.role,
    coalesce(tf.teamfights, 0) AS teamfights,
    coalesce(m.teamfights_in, 0) AS teamfights_in,
    coalesce(m.teamfights_decided, 0) AS teamfights_decided,
    coalesce(m.teamfights_won, 0) AS teamfights_won,
    coalesce(m.teamfights_survived, 0) AS teamfights_survived,
    coalesce(m.duels_decided, 0) AS duels_decided,
    coalesce(m.duels_won, 0) AS duels_won,
    p.double_kills + p.triple_kills + p.quadra_kills + p.penta_kills AS multikills
FROM stg_participants p
LEFT JOIN tf ON tf.match_key = p.match_key
LEFT JOIN mine m ON m.match_key = p.match_key AND m.player_id = p.player_id
WHERE p.role IS NOT NULL
