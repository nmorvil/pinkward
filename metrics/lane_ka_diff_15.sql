-- label: K+A diff before 15
-- short: KAD@15
-- description: Kills + assists minus lane opponent's, before 15:00 (bot lane compared as a duo)
-- direction: higher
-- unit: count
-- category: lane
SELECT player_id, match_key, role, ka_diff AS value FROM lane_minute_diff WHERE minute = 15
