-- label: Wards killed /min
-- short: WCPM
-- description: Enemy wards destroyed per minute
-- label.fr: Balises détruites /min
-- short.fr: BDPM
-- description.fr: Balises ennemies détruites par minute
-- direction: higher
-- unit: /min
-- category: vision
SELECT player_id, match_key, role, sum(killed) / (sum(phase_s) / 60.0) AS value
FROM vis_wards_by_phase
GROUP BY ALL
HAVING sum(phase_s) > 0
