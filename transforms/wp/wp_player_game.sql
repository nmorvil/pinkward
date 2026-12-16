-- The win probability credit of each player in each game, summed from wp_credit (one row per kill and player
-- involved). credit: every kill the player took part in or died in. deaths, death_credit: the kills where the player
-- died, and their credit (negative). kills, open_kills: the kills and assists, and those while the game was still open
-- (wp_open_min to wp_open_max).
-- unique_key: match_key
SELECT match_key, player_id,
    sum(credit) AS credit,
    count(*) FILTER (involvement = 'victim') AS deaths,
    sum(credit) FILTER (involvement = 'victim') AS death_credit,
    count(*) FILTER (involvement IN ('killer', 'assist')) AS kills,
    count(*) FILTER (involvement IN ('killer', 'assist') AND is_open) AS open_kills
FROM wp_credit
GROUP BY match_key, player_id
