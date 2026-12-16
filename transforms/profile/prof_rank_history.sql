-- A player's ranked solo history, one row per state of their entry: a state starts at the first reading where the
-- tier, the division, the LP, the wins or the losses differ from the reading before, and lasts until the last reading
-- that still shows it (`seen_until`). The apex leagues are read at every pass and the others once a day: most
-- readings repeat the one before, and are not kept.
-- `ladder` puts every entry on one continuous scale: 400 per tier and 100 per division up to Diamond, then the LP of
-- the apex tiers above Master 0, which share one LP pool (Diamond I 75 LP = 2775 < Master 0 LP = 2800).
-- unique_key: player_id
WITH r AS (
    SELECT pw_player_id(puuid) AS player_id, collected_at, queueType, tier, rank, leaguePoints AS league_points, wins, losses
    FROM riot_league
    WHERE queueType = 'RANKED_SOLO_5x5'
),
c AS (
    SELECT *,
        (tier, rank, league_points, wins, losses) IS DISTINCT FROM
            lag((tier, rank, league_points, wins, losses)) OVER (PARTITION BY player_id ORDER BY collected_at, league_points) AS changed
    FROM r
),
s AS (
    SELECT *, sum(changed::INTEGER) OVER (PARTITION BY player_id ORDER BY collected_at, league_points) AS state
    FROM c
)
SELECT
    player_id,
    min(collected_at) AS collected_at,
    max(collected_at) AS seen_until,
    any_value(queueType) AS queue_type,
    any_value(tier) AS tier,
    any_value(rank) AS rank,
    any_value(league_points) AS league_points,
    any_value(wins) AS wins,
    any_value(losses) AS losses,
    any_value(
        CASE tier
            WHEN 'IRON' THEN 0 WHEN 'BRONZE' THEN 1 WHEN 'SILVER' THEN 2 WHEN 'GOLD' THEN 3
            WHEN 'PLATINUM' THEN 4 WHEN 'EMERALD' THEN 5 WHEN 'DIAMOND' THEN 6 ELSE 7
        END * 400
        + CASE WHEN tier IN ('MASTER', 'GRANDMASTER', 'CHALLENGER') THEN 0
               ELSE (4 - CASE rank WHEN 'I' THEN 1 WHEN 'II' THEN 2 WHEN 'III' THEN 3 ELSE 4 END) * 100 END
        + league_points
    ) AS ladder
FROM s
GROUP BY player_id, state
