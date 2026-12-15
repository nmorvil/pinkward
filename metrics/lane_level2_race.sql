-- label: Level 2 race won
-- short: LVL2 WIN
-- description: 1 if the player (or the bot duo) reached level 2 before the lane opponent, else 0
-- label.fr: Course au niveau 2 gagnée
-- short.fr: NIV2 GAGNÉ
-- description.fr: 1 si le joueur (ou le duo bot) atteint le niveau 2 avant son adversaire de lane, sinon 0
-- direction: higher
-- unit: %
-- category: lane
SELECT player_id, match_key, role, (lane_ts_s < opp_lane_ts_s)::INTEGER AS value FROM lane_firsts WHERE key = 'level_2' AND role <> 'JUNGLE' AND opp_lane_ts_s IS NOT NULL
