-- One row per player and champion, most played first: games, share of the player's games and cumulative games.
-- role is the player's main role (the role their profile metrics are ranked in).
-- unique_key: player_id
WITH c AS (
    SELECT player_id, champion_id, any_value(champion_name) AS champion_name, count(*) AS games, sum(win::INTEGER) AS wins
    FROM stg_participants
    GROUP BY player_id, champion_id
)
SELECT
    c.player_id, r.role, c.champion_id, c.champion_name, c.games, c.wins,
    r.games AS total_games,
    c.games * 1.0 / r.games AS share,
    row_number() OVER w AS rank,
    sum(c.games) OVER (w ROWS UNBOUNDED PRECEDING) AS cum_games
FROM c
JOIN prof_main_role r USING (player_id)
WINDOW w AS (PARTITION BY c.player_id ORDER BY c.games DESC, c.champion_id)
