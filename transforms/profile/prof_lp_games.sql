-- The LP a game won or lost, only where it can be told for sure. Between two consecutive states of the player's
-- entry (`prof_rank_history`), the entry counts exactly one more game, and exactly one collected game of the player
-- ended in that interval: after the last reading of the first state (so that reading did not count it) and at least
-- `lp_league_lag_s` before the first reading of the second (so that one did), with the same result. No other game of
-- theirs ended from `lp_league_lag_s` before the first reading to the second: one counted late would be the one.
-- lp_delta is the change of `ladder`, so a promotion or a demotion counts its real LP.
-- unique_key: player_id
WITH steps AS (
    SELECT
        player_id,
        seen_until AS t0,
        lead(collected_at) OVER w AS t1,
        lead(ladder) OVER w - ladder AS lp_delta,
        lead(wins) OVER w - wins AS won,
        lead(losses) OVER w - losses AS lost
    FROM prof_rank_history
    WINDOW w AS (PARTITION BY player_id ORDER BY collected_at)
),
games AS (
    SELECT player_id, match_key, win, game_start + to_seconds(duration_s) AS game_end
    FROM stg_participants
),
near AS (
    SELECT s.player_id, s.t0, s.t1, s.lp_delta, s.won, g.match_key, g.win, g.game_end
    FROM steps s
    JOIN games g
      ON g.player_id = s.player_id
     AND g.game_end > s.t0 - to_seconds(getvariable('lp_league_lag_s'))
     AND g.game_end <= s.t1
    WHERE s.won + s.lost = 1
)
SELECT player_id, any_value(match_key) AS match_key, any_value(lp_delta) AS lp_delta
FROM near
GROUP BY player_id, t0
HAVING count(*) = 1
   AND any_value(game_end) > any_value(t0)
   AND any_value(game_end) <= any_value(t1) - to_seconds(getvariable('lp_league_lag_s'))
   AND any_value(win) = (any_value(won) = 1)
