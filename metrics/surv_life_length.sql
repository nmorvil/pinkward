-- label: Average time alive
-- short: LIFE
-- description: Time alive (game length minus time dead) divided by deaths plus one
-- label.fr: Temps de vie moyen
-- short.fr: VIE
-- description.fr: Temps en vie (durée de la partie moins temps mort) divisé par morts plus un
-- direction: higher
-- unit: s
-- category: survival
SELECT player_id, match_key, role, (duration_s - time_dead_s)::DOUBLE / (deaths + 1) AS value
FROM surv_player_game
