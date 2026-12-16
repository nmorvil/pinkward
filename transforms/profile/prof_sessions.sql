-- Every game of a player with its session: games less than `session_gap_s` apart (end of one to start of the next) share a session.
-- prev_win is the result of the previous game of the same session (NULL for the first game of a session).
-- unique_key: player_id
WITH g AS (
    SELECT player_id, match_key, game_start, game_start + to_seconds(duration_s) AS game_end, win
    FROM stg_participants
),
l AS (
    SELECT *,
        lag(game_end) OVER w AS prev_end,
        lag(win) OVER w AS prev_result
    FROM g
    WINDOW w AS (PARTITION BY player_id ORDER BY game_start, match_key)
),
s AS (
    SELECT *,
        coalesce(date_diff('second', prev_end, game_start), 1e9) > getvariable('session_gap_s') AS new_session,
        sum(CASE WHEN coalesce(date_diff('second', prev_end, game_start), 1e9) > getvariable('session_gap_s') THEN 1 ELSE 0 END)
            OVER (PARTITION BY player_id ORDER BY game_start, match_key) AS session_no
    FROM l
)
SELECT
    player_id, match_key, session_no,
    row_number() OVER (PARTITION BY player_id, session_no ORDER BY game_start, match_key) AS session_game_no,
    CASE WHEN new_session THEN NULL ELSE prev_result END AS prev_win
FROM s
