-- Every puuid resolved from a Riot ID or ranked (`tracked`: resolved from a Riot ID of [collect] players).
-- player_id is what the other tables join on; puuid names the player in the API.
-- unique_key: player_id
WITH tracked AS (
    SELECT puuid FROM riot_accounts UNION SELECT puuid FROM riot_league
),
-- An account is fetched again when its player is resolved again: its latest Riot ID only.
accounts AS (
    SELECT puuid, gameName || '#' || tagLine AS riot_id FROM riot_accounts
    QUALIFY row_number() OVER (PARTITION BY puuid ORDER BY collected_at DESC) = 1
),
games AS (
    SELECT p.*, m.game_start
    FROM stg_participants p
    JOIN stg_matches m USING (match_key)
),
seen AS (
    SELECT
        player_id,
        arg_max(riot_id, game_start) AS riot_id,
        mode(role ORDER BY game_start DESC) AS main_role,
        count(*) AS games,
        avg(win::INTEGER) AS winrate
    FROM games
    GROUP BY player_id
)
SELECT
    pw_player_id(t.puuid) AS player_id,
    t.puuid,
    coalesce(a.riot_id, s.riot_id) AS riot_id,
    s.main_role,
    coalesce(s.games, 0) AS games,
    s.winrate,
    l.tier,
    l.rank,
    l.league_points,
    t.puuid IN (SELECT puuid FROM accounts) AS tracked
FROM tracked t
LEFT JOIN accounts a USING (puuid)
LEFT JOIN seen s ON s.player_id = pw_player_id(t.puuid)
LEFT JOIN stg_league l USING (puuid)
