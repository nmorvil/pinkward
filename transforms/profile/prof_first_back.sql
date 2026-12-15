-- First back to base of each player: the first shop visit after the starting purchases that spends at least
-- first_back_gold_min (a visit buying only potions or wards does not count).
-- unique_key: match_key
-- A visit after the starting purchases is one that starts at start_buys_s or later (back_no >= 1), and the first of
-- them is the earliest: no window is needed on top of the visits (two of them were a sixth of the model).
SELECT b.match_key, b.player_id, p.role, min(b.start_s) AS start_s, arg_min(b.gold_spent, b.start_s) AS gold_spent
FROM prof_item_backs b
JOIN stg_participants p ON p.match_key = b.match_key AND p.player_id = b.player_id
WHERE b.start_s >= getvariable('start_buys_s') AND b.gold_spent >= getvariable('first_back_gold_min')
    AND p.role IS NOT NULL
GROUP BY b.match_key, b.player_id, p.role
