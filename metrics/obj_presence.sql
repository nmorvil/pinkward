-- label: Objective presence
-- short: OBJ%
-- description: Share of the team's dragons, grubs, heralds, barons where he got the kill or an assist
-- label.fr: Présence aux objectifs
-- short.fr: OBJ%
-- description.fr: Part des dragons, larves, Hérauts et Nashors de l'équipe où il a obtenu le kill ou une assist
-- direction: higher
-- unit: %
-- category: objectives
-- featured: true
SELECT player_id, match_key, role, avg(present::int) AS value
FROM obj_presence_units
GROUP BY player_id, match_key, role
