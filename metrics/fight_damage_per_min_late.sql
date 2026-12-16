-- label: Damage per min (late)
-- short: DPM L
-- description: Damage to champions per minute in the late game phase (complete phases only)
-- direction: higher
-- unit: /min
-- category: combat
SELECT player_id, match_key, role, damage / (played_s / 60.0) AS value
FROM fight_player_phase WHERE phase = 'late' AND damage IS NOT NULL
