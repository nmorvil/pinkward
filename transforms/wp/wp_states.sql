-- Game state after each important event (and the one before it), from team 100's point of view.
-- One row per (match, event, state): state = 'before' | 'after'. Only exact, dated events: no gold (known only at whole minutes).
-- Add a variable here (a numeric column) and wp_model picks it up on its own; add a new key/text column to wp_model's `-- keys:`.
-- Interactions with time: a kill is worth less late (a lead is easier to lose back), so kills also get a `_m` variable (diff * minutes / wp_time_scale_min).
-- Independent of the player: the same state feeds the model and the application of the model.
-- materialized: view
WITH ev AS (
    -- one row per event, `team` = the team that benefits (killer, taker, destroyer)
    SELECT match_key, event_id, ts_ms, 'kill' AS kind, killer_team_id AS team FROM stg_kills
    UNION ALL
    SELECT match_key, event_id, ts_ms,
        CASE WHEN type = 'TURRET_PLATE_DESTROYED' THEN 'plate'
             WHEN building_type = 'INHIBITOR_BUILDING' THEN 'inhibitor' ELSE 'tower' END,
        300 - team_id
    FROM stg_buildings
    UNION ALL
    SELECT match_key, event_id, ts_ms,
        CASE WHEN monster_type = 'DRAGON' AND monster_sub_type = 'ELDER_DRAGON' THEN 'elder'
             WHEN monster_type = 'DRAGON' THEN 'dragon'
             WHEN monster_type = 'HORDE' THEN 'grub'
             WHEN monster_type = 'RIFTHERALD' THEN 'herald'
             WHEN monster_type = 'BARON_NASHOR' THEN 'baron'
             ELSE lower(monster_type) END,
        team_id
    FROM stg_objectives
    WHERE team_id IN (100, 200)
),
-- delta of each counter caused by the event (team 100 minus team 200)
delta AS (
    SELECT *,
        CASE team WHEN 100 THEN 1 ELSE -1 END AS s,
        s * (kind = 'kill')::INT AS kills,
        s * (kind = 'tower')::INT AS towers,
        s * (kind = 'plate')::INT AS plates,
        s * (kind = 'inhibitor')::INT AS inhibs,
        s * (kind = 'dragon')::INT AS dragons,
        s * (kind = 'elder')::INT AS elders,
        s * (kind = 'grub')::INT AS grubs,
        s * (kind = 'herald')::INT AS heralds,
        s * (kind = 'baron')::INT AS barons,
        (kind = 'dragon' AND team = 100)::INT AS dragons_100,
        (kind = 'dragon' AND team = 200)::INT AS dragons_200
    FROM ev
),
cum AS MATERIALIZED (
    SELECT d.*,
        sum(kills) OVER w AS kills_a, sum(towers) OVER w AS towers_a, sum(plates) OVER w AS plates_a,
        sum(inhibs) OVER w AS inhibs_a, sum(dragons) OVER w AS dragons_a, sum(grubs) OVER w AS grubs_a,
        sum(heralds) OVER w AS heralds_a, sum(barons) OVER w AS barons_a,
        sum(dragons_100) OVER w AS dragons_100_a, sum(dragons_200) OVER w AS dragons_200_a,
        -- buffs still running: baron / elder taken within their duration (exact times, expiry on death is unknown)
        sum(barons) OVER (PARTITION BY match_key ORDER BY ts_ms
            RANGE BETWEEN (1000 * getvariable('wp_baron_buff_s') - 1) PRECEDING AND CURRENT ROW) AS baron_buff_a,
        sum(elders) OVER (PARTITION BY match_key ORDER BY ts_ms
            RANGE BETWEEN (1000 * getvariable('wp_elder_buff_s') - 1) PRECEDING AND CURRENT ROW) AS elder_buff_a
    FROM delta d
    WINDOW w AS (PARTITION BY match_key ORDER BY ts_ms, event_id ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW)
),
states AS (
    SELECT match_key, event_id, ts_ms, kind, team, 'after' AS state,
        kills_a AS kills, towers_a AS towers, plates_a AS plates, inhibs_a AS inhibs, dragons_a AS dragons,
        grubs_a AS grubs, heralds_a AS heralds, barons_a AS barons,
        dragons_100_a AS dragons_100, dragons_200_a AS dragons_200, baron_buff_a AS baron_buff, elder_buff_a AS elder_buff
    FROM cum
    UNION ALL
    SELECT match_key, event_id, ts_ms, kind, team, 'before',
        kills_a - kills, towers_a - towers, plates_a - plates, inhibs_a - inhibs, dragons_a - dragons,
        grubs_a - grubs, heralds_a - heralds, barons_a - barons,
        dragons_100_a - dragons_100, dragons_200_a - dragons_200,
        baron_buff_a - barons, elder_buff_a - elders
    FROM cum
)
SELECT
    s.match_key, s.event_id, s.ts_ms, s.kind, s.team, s.state,
    (m.win)::INT AS win,
    s.ts_ms / 60000.0 / getvariable('wp_time_scale_min') AS time_m,
    s.kills AS kill_diff,
    s.kills * s.ts_ms / 60000.0 / getvariable('wp_time_scale_min') AS kill_diff_m,
    s.towers AS tower_diff,
    s.plates AS plate_diff,
    s.inhibs AS inhib_diff,
    s.dragons AS dragon_diff,
    (s.dragons_100 >= getvariable('wp_soul_dragons'))::INT - (s.dragons_200 >= getvariable('wp_soul_dragons'))::INT AS soul_diff,
    s.elder_buff AS elder_buff_diff,
    s.grubs AS grub_diff,
    s.heralds AS herald_diff,
    s.barons AS baron_diff,
    s.baron_buff AS baron_buff_diff
FROM states s
JOIN (SELECT match_key, bool_or(win) AS win FROM stg_participants WHERE team_id = 100 GROUP BY match_key) m USING (match_key)
