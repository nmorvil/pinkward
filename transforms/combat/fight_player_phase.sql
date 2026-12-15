-- One row per player, match and game phase actually played for at least phase_min_s seconds.
-- team_kills counts every kill of the team in the phase. damage is the damage dealt to champions during the phase,
-- from frames on exact minutes and the final total: NULL when an early or mid phase was not played to its end.
-- unique_key: match_key
WITH phases AS (
    SELECT * FROM (VALUES
        ('early', 0, getvariable('phase_early_end_s')),
        ('mid', getvariable('phase_early_end_s'), getvariable('phase_mid_end_s')),
        ('late', getvariable('phase_mid_end_s'), 1000000)
    ) t(phase, start_s, end_s)
),
base AS (
    SELECT
        p.match_key, p.player_id, p.participant_id, p.team_id, p.role, f.phase, f.start_s,
        least(p.duration_s, f.end_s) - f.start_s AS played_s,
        f.end_s, p.duration_s, p.damage_to_champions AS final_damage
    FROM stg_participants p
    CROSS JOIN phases f
    WHERE least(p.duration_s, f.end_s) - f.start_s >= getvariable('phase_min_s')
),
team AS (
    SELECT match_key, killer_team_id AS team_id, phase, count(*) AS team_kills
    FROM stg_kills GROUP BY ALL
),
mine AS (
    SELECT match_key, player_id, phase,
        count(*) FILTER (involvement = 'killer') AS kills,
        count(*) FILTER (involvement = 'assist') AS assists,
        count(*) FILTER (involvement = 'victim') AS deaths
    FROM stg_kill_involvement GROUP BY ALL
),
-- Only the frames at the bounds of the phases: the filter reaches the Parquet scan, where joining every frame of
-- every game twice ran out of memory on 1,000,000 games.
frames AS MATERIALIZED (
    SELECT match_key, participant_id, minute, damage_to_champions
    FROM stg_frames
    WHERE minute * 60 IN (0, getvariable('phase_early_end_s'), getvariable('phase_mid_end_s'))
)
SELECT
    b.match_key, b.player_id, b.team_id, b.role, b.phase, b.played_s,
    coalesce(m.kills, 0) AS kills, coalesce(m.assists, 0) AS assists, coalesce(m.deaths, 0) AS deaths,
    coalesce(t.team_kills, 0) AS team_kills,
    CASE
        WHEN b.phase = 'late' THEN b.final_damage - fs.damage_to_champions
        WHEN b.duration_s >= b.end_s THEN fe.damage_to_champions - coalesce(fs.damage_to_champions, 0)
    END AS damage
FROM base b
LEFT JOIN team t ON t.match_key = b.match_key AND t.team_id = b.team_id AND t.phase = b.phase
LEFT JOIN mine m ON m.match_key = b.match_key AND m.player_id = b.player_id AND m.phase = b.phase
LEFT JOIN frames fs ON fs.match_key = b.match_key AND fs.participant_id = b.participant_id AND fs.minute = b.start_s / 60
LEFT JOIN frames fe ON fe.match_key = b.match_key AND fe.participant_id = b.participant_id AND fe.minute = b.end_s / 60
