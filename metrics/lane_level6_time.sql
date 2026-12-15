-- label: Level 6 time
-- short: LVL6
-- description: Time at which the player reached level 6
-- label.fr: Moment du niveau 6
-- short.fr: NIV6
-- description.fr: Moment où le joueur atteint le niveau 6
-- direction: lower
-- unit: s
-- category: lane
SELECT player_id, match_key, role, ts_s AS value FROM lane_firsts WHERE key = 'level_6'
