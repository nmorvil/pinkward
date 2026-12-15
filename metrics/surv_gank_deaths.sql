-- label: Deaths to ganks
-- short: GANK D
-- description: Deaths before gank_end_s where the enemy jungler took part (non-junglers, games reaching that time)
-- direction: lower
-- unit: count
-- category: survival
SELECT player_id, match_key, role, gank_deaths::DOUBLE AS value
FROM surv_player_game WHERE role <> 'JUNGLE' AND duration_s >= getvariable('gank_end_s')
