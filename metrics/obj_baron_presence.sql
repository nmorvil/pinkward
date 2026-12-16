-- label: Baron presence
-- short: BARON%
-- description: Share of the team's barons where he got the kill or an assist
-- direction: higher
-- unit: %
-- category: objectives
SELECT player_id, match_key, role, avg(present::int) AS value
FROM obj_presence_units
WHERE monster_type = 'BARON_NASHOR'
GROUP BY player_id, match_key, role
