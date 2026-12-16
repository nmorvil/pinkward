-- label: Wards /min (early)
-- short: WPM E
-- description: Wards placed per minute of the early phase played
-- direction: higher
-- unit: /min
-- category: vision
SELECT player_id, match_key, role, placed / (phase_s / 60.0) AS value
FROM vis_wards_by_phase
WHERE phase = 'early' AND phase_s >= getvariable('phase_min_s')
