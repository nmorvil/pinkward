-- label: CS per minute at 10
-- short: CSM@10
-- description: Lane and jungle CS at 10:00, divided by 10
-- direction: higher
-- unit: CS/min
-- category: lane
-- featured: true
SELECT player_id, match_key, role, cs / 10.0 AS value FROM lane_minute WHERE minute = 10
