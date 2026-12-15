-- One row per participant and minute (frame n = minute n), with the player_id, team, role and game length of the
-- participant (their join is already made: the models reading frames need not join stg_participants again).
-- Every other field is in riot_frames.
-- materialized: view
SELECT
    p.match_key,
    f.minute,
    f.participantId AS participant_id,
    p.player_id,
    p.team_id,
    p.role,
    p.duration_s,
    f.totalGold AS total_gold,
    f.xp,
    f.level,
    coalesce(f.minionsKilled, 0) + coalesce(f.jungleMinionsKilled, 0) AS cs,
    coalesce(f.jungleMinionsKilled, 0) AS jungle_cs,
    f.damageStats_totalDamageDoneToChampions AS damage_to_champions
FROM riot_frames f
JOIN stg_participants p ON p.match_id = f.match_id AND p.participant_id = f.participantId
