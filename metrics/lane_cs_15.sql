-- label: CS at 15
-- short: CS@15
-- description: Lane and jungle CS at 15:00
-- label.fr: CS à 15
-- short.fr: CS@15
-- description.fr: CS de lane et de jungle à 15:00
-- direction: higher
-- unit: CS
-- category: lane
SELECT player_id, match_key, role, cs AS value FROM lane_minute WHERE minute = 15
