-- One row per player, game and phase (early / mid / late): wards placed (total and by type), wards destroyed, seconds played.
-- Real wards only: SIGHT_WARD, YELLOW_TRINKET, BLUE_TRINKET, CONTROL_WARD. Excluded: ward_type UNDEFINED (~105k placed
-- events, made by champion units: Zyra plants, Nidalee traps, Bard chimes, Jhin traps, Yorick, Shen, Zoe...) and TEEMO_MUSHROOM.
-- unique_key: match_key
WITH phases(phase, start_s, end_s) AS (
    VALUES ('early', 0, getvariable('phase_early_end_s')),
           ('mid', getvariable('phase_early_end_s'), getvariable('phase_mid_end_s')),
           ('late', getvariable('phase_mid_end_s'), 1000000)
),
w AS (
    SELECT match_key, player_id, phase, action, ward_type
    FROM stg_wards
    WHERE ward_type IN ('SIGHT_WARD', 'YELLOW_TRINKET', 'BLUE_TRINKET', 'CONTROL_WARD')
)
SELECT p.match_key, p.player_id, p.team_id, p.role, ph.phase,
       greatest(0, least(p.duration_s, ph.end_s) - ph.start_s) AS phase_s,
       count(*) FILTER (WHERE w.action = 'placed') AS placed,
       count(*) FILTER (WHERE w.action = 'placed' AND w.ward_type = 'CONTROL_WARD') AS control,
       count(*) FILTER (WHERE w.action = 'placed' AND w.ward_type = 'BLUE_TRINKET') AS blue,
       count(*) FILTER (WHERE w.action = 'placed' AND w.ward_type = 'YELLOW_TRINKET') AS yellow,
       count(*) FILTER (WHERE w.action = 'placed' AND w.ward_type = 'SIGHT_WARD') AS sight,
       count(*) FILTER (WHERE w.action = 'killed') AS killed
FROM stg_participants p
CROSS JOIN phases ph
LEFT JOIN w ON w.match_key = p.match_key AND w.player_id = p.player_id AND w.phase = ph.phase
GROUP BY p.match_key, p.player_id, p.team_id, p.role, ph.phase, p.duration_s, ph.start_s, ph.end_s
