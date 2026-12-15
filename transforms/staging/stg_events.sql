-- Every timeline event of non-remake matches, with exact time and the actor's player_id. One row per event.
-- Riot numbers events within each frame (minute): (match_key, event_id) is the unique key, not event_index.
-- actor = participantId (items, levels), killerId (kills, ward kills, buildings, monsters) or creatorId (wards).
-- materialized: view
SELECT
    m.match_key,
    e.minute * 100000 + e.event_index AS event_id,
    e.minute AS frame,
    e.event_index,
    e."type" AS type,
    e."timestamp" AS ts_ms,
    e."timestamp" / 1000.0 AS ts_s,
    CASE
        WHEN e."timestamp" < 1000 * getvariable('phase_early_end_s') THEN 'early'
        WHEN e."timestamp" < 1000 * getvariable('phase_mid_end_s') THEN 'mid'
        ELSE 'late'
    END AS phase,
    coalesce(e.participantId, e.killerId, e.creatorId) AS actor_id,
    a.player_id AS actor_player_id,
    a.team_id AS actor_team_id,
    a.role AS actor_role,
    e.victimId AS victim_id,
    e.assistingParticipantIds AS assist_ids,
    e.teamId AS team_id,
    e.killerTeamId AS killer_team_id,
    e.position_x AS x,
    e.position_y AS y,
    e.bounty,
    e.shutdownBounty AS shutdown_bounty,
    e.buildingType AS building_type,
    e.towerType AS tower_type,
    e.laneType AS lane_type,
    e.monsterType AS monster_type,
    e.monsterSubType AS monster_sub_type,
    e.wardType AS ward_type,
    e.itemId AS item_id,
    e.skillSlot AS skill_slot,
    e."level" AS level,
    e.killType AS kill_type,
    e.multiKillLength AS multi_kill_length
FROM riot_events e
JOIN stg_matches m ON m.match_id = e.match_id AND NOT m.is_remake
LEFT JOIN stg_participants a ON a.match_key = m.match_key AND a.participant_id = coalesce(e.participantId, e.killerId, e.creatorId)
