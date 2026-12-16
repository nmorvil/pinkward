-- One row per player and per objective "unit" taken by his team, with whether he was killer or assistant.
-- Units are each dragon, baron, herald and Atakhan kill; the void grubs of a team in a game count as ONE unit
-- (3 grubs a game, a lone jungler often clears them all, so counting each grub would weigh 3x too much).
-- Kills with no champion credit (killer_id 0, e.g. herald killed by its own charge) are skipped: nobody could be present.
-- materialized: view
WITH ev AS (
    SELECT match_key, team_id, monster_type, ts_ms, killer_id, assist_ids,
           CASE WHEN monster_type = 'HORDE' THEN -1 ELSE event_id END AS ukey
    FROM stg_objectives
    WHERE monster_type IN ('DRAGON', 'HORDE', 'RIFTHERALD', 'BARON_NASHOR', 'ATAKHAN')
      AND coalesce(killer_id, 0) > 0
)
SELECT p.match_key, p.player_id, p.role, ev.monster_type, ev.ukey,
       bool_or(ev.killer_id = p.participant_id OR list_contains(ev.assist_ids, p.participant_id)) AS present
FROM ev
JOIN stg_participants p ON p.match_key = ev.match_key AND p.team_id = ev.team_id
GROUP BY ALL
