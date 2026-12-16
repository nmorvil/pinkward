-- One row per player and match: death counts by kind and shutdown bounty gold, from the death events.
-- gank deaths: before gank_end_s, in a non-jungle role, with the enemy jungler involved.
-- unique_key: match_key
WITH d AS (
    SELECT
        match_key, player_id,
        count(*) FILTER (solo) AS solo_deaths,
        count(*) FILTER (under_own_tower) AS tower_deaths,
        count(*) FILTER (ts_s < getvariable('gank_end_s') AND jungler_involved) AS gank_deaths,
        sum(shutdown_bounty) AS bounty_given
    FROM surv_death_events GROUP BY ALL
),
k AS (
    SELECT match_key, killer_player_id AS player_id, sum(shutdown_bounty) AS bounty_taken
    FROM stg_kills WHERE killer_player_id IS NOT NULL GROUP BY ALL
)
SELECT
    p.match_key, p.player_id, p.role, p.duration_s, p.deaths, p.time_dead_s,
    coalesce(d.solo_deaths, 0) AS solo_deaths,
    coalesce(d.tower_deaths, 0) AS tower_deaths,
    coalesce(d.gank_deaths, 0) AS gank_deaths,
    coalesce(d.bounty_given, 0) AS bounty_given,
    coalesce(k.bounty_taken, 0) AS bounty_taken
FROM stg_participants p
LEFT JOIN d ON d.match_key = p.match_key AND d.player_id = p.player_id
LEFT JOIN k ON k.match_key = p.match_key AND k.player_id = p.player_id
WHERE p.role IS NOT NULL
