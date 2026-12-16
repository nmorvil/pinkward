-- One row per player and match with their direct opponent (same role, other team). `lane` groups bot and support
-- into 'DUO', for metrics that compare the bot lane as a duo.
-- unique_key: match_key
WITH p AS (
    SELECT match_key, player_id, participant_id, team_id, role,
        CASE WHEN role IN ('BOTTOM', 'UTILITY') THEN 'DUO' ELSE role END AS lane
    FROM stg_participants
    WHERE role IS NOT NULL
)
SELECT
    a.match_key, a.player_id, a.participant_id, a.team_id, a.role, a.lane,
    b.player_id AS opponent_player_id,
    b.participant_id AS opponent_participant_id,
    b.role AS opponent_role
FROM p a
JOIN p b ON b.match_key = a.match_key AND b.team_id <> a.team_id AND b.role = a.role
