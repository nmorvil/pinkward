-- label: XP diff at 15
-- short: XPD@15
-- description: Player XP minus lane opponent XP at 15:00 (bot lane compared as a duo)
-- direction: higher
-- unit: XP
-- category: lane
SELECT player_id, match_key, role, xp_diff AS value FROM lane_minute_diff WHERE minute = 15
