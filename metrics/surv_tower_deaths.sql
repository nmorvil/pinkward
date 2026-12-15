-- label: Deaths under own turret
-- short: TWR D
-- description: Deaths close to a standing turret of the player's team (dives)
-- label.fr: Morts sous sa tourelle
-- short.fr: TOUR M
-- description.fr: Morts près d'une tourelle encore debout de l'équipe du joueur (dives)
-- direction: lower
-- unit: count
-- category: survival
SELECT player_id, match_key, role, tower_deaths::DOUBLE AS value
FROM surv_player_game
