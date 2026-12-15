-- label: Damage per minute
-- short: DPM
-- description: Damage dealt to champions per minute over the whole game
-- label.fr: Dégâts par minute
-- short.fr: DPM
-- description.fr: Dégâts infligés aux champions par minute sur toute la partie
-- direction: higher
-- unit: /min
-- category: combat
-- featured: true
SELECT player_id, match_key, role, damage_to_champions / (duration_s / 60.0) AS value
FROM stg_participants WHERE role IS NOT NULL AND duration_s > 0
