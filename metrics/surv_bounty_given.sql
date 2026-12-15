-- label: Shutdown gold given
-- short: SHUT GIVEN
-- description: Shutdown bounty gold given to the enemy by the player's deaths
-- label.fr: Or de shutdown offert
-- short.fr: SHUT OFFERT
-- description.fr: Or de prime (shutdown) donné à l'ennemi par les morts du joueur
-- direction: lower
-- unit: gold
-- category: survival
SELECT player_id, match_key, role, bounty_given::DOUBLE AS value
FROM surv_player_game
