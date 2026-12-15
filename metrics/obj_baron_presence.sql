-- label: Baron presence
-- short: BARON%
-- description: Share of the team's barons where he got the kill or an assist
-- label.fr: Présence au Nashor
-- short.fr: NASHOR%
-- description.fr: Part des Nashors de l'équipe où il a obtenu le kill ou une assist
-- direction: higher
-- unit: %
-- category: objectives
SELECT player_id, match_key, role, avg(present::int) AS value
FROM obj_presence_units
WHERE monster_type = 'BARON_NASHOR'
GROUP BY player_id, match_key, role
