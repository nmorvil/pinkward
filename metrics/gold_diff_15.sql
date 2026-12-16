-- label: Gold diff at 15
-- short: GD@15
-- description: Player gold minus lane opponent gold at 15:00 (bot lane compared as a duo)
-- direction: higher
-- unit: gold
-- category: lane
-- featured: true
SELECT player_id, match_key, role, gold_diff AS value FROM lane_minute_diff WHERE minute = 15
