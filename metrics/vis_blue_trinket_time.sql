-- label: Blue trinket swap
-- short: BLUE
-- description: Time of the first Farsight Alteration ward placed (players who swap only)
-- label.fr: Passage à la balise bleue
-- short.fr: BLEUE
-- description.fr: Moment de la première balise Vision lointaine posée (joueurs qui changent de trinket seulement)
-- direction: none
-- unit: s
-- category: vision
SELECT w.player_id, w.match_key, p.role, min(w.ts_s) AS value
FROM stg_wards w
JOIN stg_participants p ON p.match_key = w.match_key AND p.player_id = w.player_id
WHERE w.action = 'placed' AND w.ward_type = 'BLUE_TRINKET'
GROUP BY ALL
