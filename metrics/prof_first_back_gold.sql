-- label: Gold spent at first back
-- short: BACK GOLD
-- description: Net gold spent in the first shop visit after the starting purchases
-- direction: none
-- unit: gold
-- category: economy
SELECT player_id, match_key, role, gold_spent AS value FROM prof_first_back
