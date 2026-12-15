-- label: Wards /min (late)
-- short: WPM L
-- description: Wards placed per minute of the late phase played
-- label.fr: Balises /min (fin)
-- short.fr: BPM F
-- description.fr: Balises posées par minute de la phase de fin jouée
-- direction: higher
-- unit: /min
-- category: vision
SELECT player_id, match_key, role, placed / (phase_s / 60.0) AS value
FROM vis_wards_by_phase
WHERE phase = 'late' AND phase_s >= getvariable('phase_min_s')
