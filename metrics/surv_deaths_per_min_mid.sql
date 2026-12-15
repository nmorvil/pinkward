-- label: Deaths per min (mid)
-- short: DTH M
-- description: Deaths per minute played in the mid game phase
-- direction: lower
-- unit: /min
-- category: survival
SELECT player_id, match_key, role, deaths / (played_s / 60.0) AS value
FROM fight_player_phase WHERE phase = 'mid'
