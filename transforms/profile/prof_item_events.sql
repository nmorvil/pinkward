-- Gold actually spent in the shop, by player and instant: a purchase costs the item's total price minus the
-- components it consumes (destroyed at the same millisecond); undone purchases and sales give gold back.
-- gold_spent is negative for a refund.
-- materialized: view
WITH shop AS MATERIALIZED (
    -- one read of the shop events, with the price of each item
    SELECT i.match_key, i.player_id, i.ts_ms, i.ts_s, i.action, c.gold_total, c.gold_sell
    FROM stg_items i JOIN stg_items_catalog c USING (item_id)
    WHERE i.action IN ('purchased', 'destroyed', 'sold')
),
at_instant AS (
    SELECT match_key, player_id, ts_ms, any_value(ts_s) AS ts_s,
        count(*) FILTER (action = 'purchased') AS buys,
        sum(gold_total) FILTER (action = 'purchased') AS bought,
        sum(gold_total) FILTER (action = 'destroyed') AS consumed,
        count(*) FILTER (action = 'sold') AS sales,
        -sum(gold_sell) FILTER (action = 'sold') AS sold
    FROM shop
    GROUP BY match_key, player_id, ts_ms
),
undos AS (
    SELECT p.match_key, p.player_id, e.timestamp AS ts_ms, e.timestamp / 1000.0 AS ts_s, -sum(e.goldGain) AS gold
    FROM riot_events e
    JOIN stg_participants p ON p.match_id = e.match_id AND p.participant_id = e.participantId
    WHERE e.type = 'ITEM_UNDO'
    GROUP BY p.match_key, p.player_id, e.timestamp
)
SELECT match_key, player_id, ts_ms, ts_s, greatest(bought - coalesce(consumed, 0), 0) AS gold_spent
FROM at_instant WHERE buys > 0
UNION ALL
SELECT match_key, player_id, ts_ms, ts_s, sold FROM at_instant WHERE sales > 0
UNION ALL
SELECT match_key, player_id, ts_ms, ts_s, gold FROM undos
