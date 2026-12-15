-- label: Damage per min (early)
-- short: DPM E
-- description: Damage to champions per minute in the early game phase (complete phases only)
-- label.fr: Dégâts par min (début)
-- short.fr: DPM D
-- description.fr: Dégâts aux champions par minute en début de partie (phases complètes seulement)
-- direction: higher
-- unit: /min
-- category: combat
SELECT player_id, match_key, role, damage / (played_s / 60.0) AS value
FROM fight_player_phase WHERE phase = 'early' AND damage IS NOT NULL
