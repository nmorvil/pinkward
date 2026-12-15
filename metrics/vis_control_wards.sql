-- label: Control wards
-- short: CW
-- description: Control wards (pinks) placed in the game
-- label.fr: Balises de contrôle
-- short.fr: BC
-- description.fr: Balises de contrôle (pinks) posées dans la partie
-- direction: higher
-- unit: count
-- category: vision
-- featured: true
SELECT player_id, match_key, role, sum(control) AS value
FROM vis_wards_by_phase
GROUP BY ALL
