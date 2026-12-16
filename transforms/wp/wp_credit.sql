-- Who gets the value of each kill: one row per (kill, player involved).
-- The killer gets wp_killer_share of the win probability added (all of it with no assist); assistants split the rest equally.
-- The victim loses the whole change (a death costs what the kill gained). `share` x `wpa` = credit.
-- `wp_team` = win probability of the player's own team before the kill; `is_open` = still in [wp_open_min, wp_open_max].
-- materialized: view
-- A view: the metrics read the sums of wp_player_game, and a table of every kill and player weighed 9 GB at a million
-- games. A metric that needs the detail (the minute, the win probability) can read this view.
-- The involved players are unnested from each kill with its columns: joining them back to the kills on
-- (match_key, event_id) built a hash table of every kill.
WITH k AS (SELECT * FROM wp_events WHERE kind = 'kill'),
roles AS (
    SELECT match_key, event_id, minutes, wpa, wp_before,
        unnest(list_concat(
            CASE WHEN actor_player_id IS NOT NULL THEN [{
                'player_id': actor_player_id, 'pid': NULL::BIGINT, 'involvement': 'killer',
                'share': (CASE WHEN len(assist_ids) = 0 THEN 1.0 ELSE getvariable('wp_killer_share') END)::DOUBLE,
                'own_team': TRUE
            }] ELSE [] END,
            list_transform(assist_ids, lambda a: {
                'player_id': NULL::BIGINT, 'pid': a, 'involvement': 'assist',
                'share': ((1 - getvariable('wp_killer_share')) / len(assist_ids))::DOUBLE, 'own_team': TRUE
            }),
            CASE WHEN victim_player_id IS NOT NULL THEN [{
                'player_id': victim_player_id, 'pid': NULL::BIGINT, 'involvement': 'victim', 'share': -1.0::DOUBLE,
                'own_team': FALSE
            }] ELSE [] END
        ), recursive := true)
    FROM k
)
SELECT r.match_key, r.event_id, coalesce(r.player_id, p.player_id) AS player_id, r.involvement, r.minutes, r.wpa,
    r.share * r.wpa AS credit,
    CASE WHEN r.own_team THEN r.wp_before ELSE 1 - r.wp_before END AS wp_team,
    CASE WHEN r.own_team THEN r.wp_before ELSE 1 - r.wp_before END
        BETWEEN getvariable('wp_open_min') AND getvariable('wp_open_max') AS is_open
FROM roles r
LEFT JOIN stg_participants p ON p.match_key = r.match_key AND p.participant_id = r.pid
WHERE r.pid IS NULL OR p.participant_id IS NOT NULL
