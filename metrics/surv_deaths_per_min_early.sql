-- label: Deaths per min (early)
-- short: DTH E
-- description: Deaths per minute played in the early game phase
-- label.fr: Morts par min (début)
-- short.fr: MRT D
-- description.fr: Morts par minute jouée en début de partie
-- direction: lower
-- unit: /min
-- category: survival
SELECT player_id, match_key, role, deaths / (played_s / 60.0) AS value
FROM fight_player_phase WHERE phase = 'early'
