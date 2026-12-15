-- One row per damage source in a champion kill: the damage a player of the killer's team dealt to the victim,
-- from victimDamageReceived (physical, magic and true damage summed). Non-player sources and executions are left
-- out, and so are the few sources of the victim's own team.
-- materialized: view
SELECT
    k.match_key, k.event_id,
    p.player_id, p.team_id, p.participant_id,
    coalesce(d.physicalDamage, 0) + coalesce(d.magicDamage, 0) + coalesce(d.trueDamage, 0) AS damage
FROM riot_kill_damage d
JOIN stg_participants p ON p.match_id = d.match_id AND p.participant_id = d.participantId
JOIN stg_kills k ON k.match_key = p.match_key AND k.event_id = d.minute * 100000 + d.event_index
WHERE d.direction = 'victimDamageReceived'
    AND d.participantId > 0
    AND k.killer_id > 0
    AND p.team_id = k.killer_team_id
