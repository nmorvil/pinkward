-- label: Level 2 race won
-- short: LVL2 WIN
-- description: 1 if the player (or the bot duo) reached level 2 before the lane opponent, else 0
-- direction: higher
-- unit: %
-- category: lane
SELECT player_id, match_key, role, (lane_ts_s < opp_lane_ts_s)::INTEGER AS value FROM lane_firsts WHERE key = 'level_2' AND role <> 'JUNGLE' AND opp_lane_ts_s IS NOT NULL
