-- label: Wards /min (mid)
-- short: WPM M
-- description: Wards placed per minute of the mid phase played
-- label.fr: Balises /min (milieu)
-- short.fr: BPM M
-- description.fr: Balises posées par minute de la phase de milieu jouée
-- direction: higher
-- unit: /min
-- category: vision
SELECT player_id, match_key, role, placed / (phase_s / 60.0) AS value
FROM vis_wards_by_phase
WHERE phase = 'mid' AND phase_s >= getvariable('phase_min_s')
