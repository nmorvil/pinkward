-- One row per player and match (remakes excluded). Every other field is in riot_participants.
-- player_id and match_key are the integers every model joins on; puuid and match_id, Riot's strings, are kept to
-- join the flat tables (riot_*) and to show.
-- unique_key: match_key
SELECT
    m.match_key,
    pw_player_id(p.puuid) AS player_id,
    p.match_id,
    p.participantId AS participant_id,
    p.puuid,
    p.riotIdGameName || '#' || p.riotIdTagline AS riot_id,
    p.teamId AS team_id,
    NULLIF(p.teamPosition, '') AS role,
    p.championId AS champion_id,
    p.championName AS champion_name,
    p.win,
    m.duration_s,
    m.game_start,
    p.kills,
    p.deaths,
    p.assists,
    coalesce(p.totalMinionsKilled, 0) + coalesce(p.neutralMinionsKilled, 0) AS cs,
    coalesce(p.neutralMinionsKilled, 0) AS jungle_cs,
    p.goldEarned AS gold_earned,
    p.goldSpent AS gold_spent,
    p.totalDamageDealtToChampions AS damage_to_champions,
    p.totalDamageTaken AS damage_taken,
    p.damageDealtToTurrets AS damage_to_turrets,
    p.totalTimeSpentDead AS time_dead_s,
    p.doubleKills AS double_kills,
    p.tripleKills AS triple_kills,
    p.quadraKills AS quadra_kills,
    p.pentaKills AS penta_kills,
    coalesce(p.gameEndedInSurrender, false) AS ended_in_surrender,
    coalesce(p.gameEndedInEarlySurrender, false) AS ended_in_early_surrender,
    p.visionScore AS vision_score
FROM riot_participants p
JOIN stg_matches m USING (match_id)
WHERE NOT m.is_remake
