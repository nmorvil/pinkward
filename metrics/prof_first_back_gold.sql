-- label: Gold spent at first back
-- short: BACK GOLD
-- description: Net gold spent in the first shop visit after the starting purchases
-- label.fr: Or dépensé au premier back
-- short.fr: OR BACK
-- description.fr: Or net dépensé lors de la première visite en boutique après les achats de départ
-- direction: none
-- unit: gold
-- category: economy
SELECT player_id, match_key, role, gold_spent AS value FROM prof_first_back
