-- label: Dragon presence
-- short: DRAG%
-- description: Share of the team's dragons where he got the kill or an assist
-- label.fr: Présence aux dragons
-- short.fr: DRAG%
-- description.fr: Part des dragons de l'équipe où il a obtenu le kill ou une assist
-- direction: higher
-- unit: %
-- category: objectives
SELECT player_id, match_key, role, avg(present::int) AS value
FROM obj_presence_units
WHERE monster_type = 'DRAGON'
GROUP BY player_id, match_key, role
