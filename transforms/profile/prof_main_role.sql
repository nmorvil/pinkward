-- Role of a player's profile metrics: the most played one, like players.main_role (a tie goes to the role played last).
-- unique_key: player_id
SELECT player_id, mode(role ORDER BY game_start DESC) AS role, count(*) AS games
FROM stg_participants
GROUP BY player_id
