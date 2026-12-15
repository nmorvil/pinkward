-- label: Wards /min
-- short: WPM
-- description: Wards placed per minute (trinkets, control and sight wards)
-- direction: higher
-- unit: /min
-- category: vision
-- featured: true
SELECT player_id, match_key, role, sum(placed) / (sum(phase_s) / 60.0) AS value
FROM vis_wards_by_phase
GROUP BY ALL
HAVING sum(phase_s) > 0
