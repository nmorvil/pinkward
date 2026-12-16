-- label: Kill damage per minute
-- short: KDPM
-- description: Damage dealt to champions in the kill events that killed them, per minute
-- direction: higher
-- unit: /min
-- category: combat
SELECT player_id, match_key, role,
    kill_damage / (duration_s / 60.0) AS value
FROM fight_player_kill_damage
WHERE duration_s > 0
