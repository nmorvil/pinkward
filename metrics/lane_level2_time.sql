-- label: Level 2 time
-- short: LVL2
-- description: Time at which the player reached level 2
-- label.fr: Moment du niveau 2
-- short.fr: NIV2
-- description.fr: Moment où le joueur atteint le niveau 2
-- direction: none
-- unit: s
-- category: lane
SELECT player_id, match_key, role, ts_s AS value FROM lane_firsts WHERE key = 'level_2'
