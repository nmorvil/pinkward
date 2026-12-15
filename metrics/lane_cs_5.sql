-- label: CS at 5
-- short: CS@5
-- description: Lane and jungle CS at 5:00
-- label.fr: CS à 5
-- short.fr: CS@5
-- description.fr: CS de lane et de jungle à 5:00
-- direction: higher
-- unit: CS
-- category: lane
SELECT player_id, match_key, role, cs AS value FROM lane_minute WHERE minute = 5
