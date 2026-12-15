-- label: First legendary item
-- short: 1ST ITEM
-- description: Time of the first completed item purchase
-- label.fr: Premier objet légendaire
-- short.fr: 1ER ITEM
-- description.fr: Moment du premier achat d'objet complet
-- direction: lower
-- unit: s
-- category: economy
-- featured: true
SELECT i.player_id, i.match_key, p.role, min(i.ts_s) AS value
FROM stg_items i
JOIN stg_items_catalog c USING (item_id)
JOIN stg_participants p ON p.match_key = i.match_key AND p.player_id = i.player_id
WHERE i.action = 'purchased' AND c.is_legendary AND p.role IS NOT NULL
GROUP BY ALL
