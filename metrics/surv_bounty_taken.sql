-- label: Shutdown gold taken
-- short: SHUT TAKEN
-- description: Shutdown bounty gold collected by the player's kills
-- label.fr: Or de shutdown pris
-- short.fr: SHUT PRIS
-- description.fr: Or de prime (shutdown) récupéré par les kills du joueur
-- direction: higher
-- unit: gold
-- category: survival
SELECT player_id, match_key, role, bounty_taken::DOUBLE AS value
FROM surv_player_game
