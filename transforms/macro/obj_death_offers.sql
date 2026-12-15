-- One row per player death: the first epic objective the ENEMY team took in the `death_offer_window_s` seconds after it
-- (monster_type NULL if none). A death counts as "offering" an objective when monster_type is not NULL.
-- materialized: view
SELECT k.match_key, k.victim_player_id AS player_id, k.ts_ms,
       arg_min(o.monster_type, o.ts_ms) AS monster_type
FROM stg_kills k
JOIN stg_participants p ON p.match_key = k.match_key AND p.player_id = k.victim_player_id
LEFT JOIN stg_objectives o
       ON o.match_key = k.match_key AND o.team_id <> p.team_id
      AND o.ts_ms > k.ts_ms AND o.ts_ms <= k.ts_ms + 1000 * getvariable('death_offer_window_s')
GROUP BY k.match_key, k.victim_player_id, k.ts_ms, k.event_id
