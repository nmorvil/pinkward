-- One row per Summoner's Rift item of the latest Data Dragon version.
-- is_legendary marks a completed item, i.e. at least `legendary_min_gold` total gold and not a consumable, boots or trinket.
-- (Boots upgrades and stack items such as Mejai's cost less; Doran's items have no recipe but cost far less.)
SELECT
    TRY_CAST(item_id AS BIGINT) AS item_id,
    name,
    gold_total,
    gold_base,
    gold_sell,
    coalesce(gold_purchasable, false) AS purchasable,
    "into" AS into_items,
    "from" AS from_items,
    tags,
    depth,
    version,
    coalesce(gold_purchasable, false)
        AND gold_total >= getvariable('legendary_min_gold')
        AND NOT list_contains(coalesce(tags, []), 'Consumable')
        AND NOT list_contains(coalesce(tags, []), 'Boots')
        AND NOT list_contains(coalesce(tags, []), 'Trinket') AS is_legendary
FROM riot_items
WHERE coalesce(maps_11, false) AND TRY_CAST(item_id AS BIGINT) < getvariable('sr_item_id_max')
QUALIFY row_number() OVER (PARTITION BY item_id ORDER BY collected_at DESC) = 1
