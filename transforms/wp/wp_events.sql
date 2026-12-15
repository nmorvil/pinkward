-- Win probability before and after each event (kill, tower, plate, inhibitor, dragon, elder, grub, herald, baron),
-- from the point of view of the team that benefits. wpa = after - before (positive: the event helped that team).
-- The model's coefficients are applied to whatever columns wp_states has: no variable is named here.
-- materialized: view
-- Each state is scored in one pass over its row: the values of the numeric columns, in column order, against the
-- coefficients of the same names (a column the model does not know weighs nothing).
WITH names AS (
    SELECT list(column_name ORDER BY column_index) AS cols
    FROM duckdb_columns()
    WHERE table_name = 'wp_states'
      AND column_name NOT IN ('match_key', 'event_id', 'ts_ms', 'kind', 'team', 'state', 'win')
),
coef AS (
    SELECT list_transform(names.cols, lambda c: coalesce(map_extract_value(m.by_feature, c), 0)) AS beta,
        coalesce(map_extract_value(m.by_feature, 'intercept'), 0) AS intercept
    FROM names, (SELECT map(list(feature), list(coefficient)) AS by_feature FROM wp_model) m
),
vals AS (
    SELECT match_key, event_id, ts_ms, kind, team, state,
        list_transform([* COLUMNS(* EXCLUDE (match_key, event_id, ts_ms, kind, team, state, win))], lambda v: coalesce(v, 0)::DOUBLE) AS x
    FROM wp_states
),
scored AS (
    SELECT v.match_key, v.event_id, v.ts_ms, v.kind, v.team, v.state,
        1 / (1 + exp(-(c.intercept + list_dot_product(v.x, c.beta)))) AS wp_100
    FROM vals v, coef c
),
-- An event has one time, kind and team: grouping on them (not any_value) lets a filter on the kind (wp_credit reads
-- the kills) go below the grouping and the scoring.
ev AS (
    SELECT match_key, event_id, ts_ms, kind, team,
        max(wp_100) FILTER (state = 'before') AS wp_100_before,
        max(wp_100) FILTER (state = 'after') AS wp_100_after
    FROM scored
    GROUP BY match_key, event_id, ts_ms, kind, team
),
-- who did it, from the typed models of the three kinds of event (reading stg_events would scan every event of every game)
actors AS (
    SELECT match_key, event_id, killer_id AS actor_id, killer_player_id AS actor_player_id, victim_id, victim_player_id, assist_ids FROM stg_kills
    UNION ALL
    SELECT match_key, event_id, killer_id, killer_player_id, NULL::BIGINT, NULL::BIGINT, assist_ids FROM stg_buildings
    UNION ALL
    SELECT match_key, event_id, killer_id, killer_player_id, NULL::BIGINT, NULL::BIGINT, assist_ids FROM stg_objectives
)
SELECT
    ev.match_key, ev.event_id, ev.ts_ms, ev.kind, ev.team,
    ev.ts_ms / 60000.0 AS minutes,
    CASE ev.team WHEN 100 THEN ev.wp_100_before ELSE 1 - ev.wp_100_before END AS wp_before,
    CASE ev.team WHEN 100 THEN ev.wp_100_after ELSE 1 - ev.wp_100_after END AS wp_after,
    CASE ev.team WHEN 100 THEN ev.wp_100_after - ev.wp_100_before ELSE ev.wp_100_before - ev.wp_100_after END AS wpa,
    e.actor_id, e.actor_player_id, e.victim_id, e.victim_player_id, coalesce(e.assist_ids, []) AS assist_ids
FROM ev
JOIN actors e ON e.match_key = ev.match_key AND e.event_id = ev.event_id
WHERE ev.wp_100_before IS NOT NULL AND ev.wp_100_after IS NOT NULL
