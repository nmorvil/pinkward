-- label: Deaths per min (late)
-- short: DTH L
-- description: Deaths per minute played in the late game phase
-- label.fr: Morts par min (fin)
-- short.fr: MRT F
-- description.fr: Morts par minute jouée en fin de partie
-- direction: lower
-- unit: /min
-- category: survival
SELECT player_id, match_key, role, deaths / (played_s / 60.0) AS value
FROM fight_player_phase WHERE phase = 'late'
