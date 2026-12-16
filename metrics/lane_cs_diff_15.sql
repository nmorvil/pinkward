-- label: CS diff at 15
-- short: CSD@15
-- description: Player CS minus lane opponent CS at 15:00 (bot lane compared as a duo)
-- direction: higher
-- unit: CS
-- category: lane
SELECT player_id, match_key, role, cs_diff AS value FROM lane_minute_diff WHERE minute = 15
