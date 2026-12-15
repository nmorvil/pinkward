-- Every game of a player with the rank of the game on that champion in our data (1 = first time we see it).
-- unique_key: player_id
SELECT
    player_id, match_key, champion_id,
    row_number() OVER (PARTITION BY player_id, champion_id ORDER BY game_start, match_key) AS champion_nth
FROM stg_participants
