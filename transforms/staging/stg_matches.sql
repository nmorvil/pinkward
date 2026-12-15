-- One row per match. match_key is the integer every model joins on; match_id, Riot's string, is kept to join the
-- flat tables (riot_*) and to show.
-- unique_key: match_key
SELECT
    pw_match_key(match_id) AS match_key,
    match_id,
    make_timestamp(gameStartTimestamp * 1000) AS game_start,
    gameDuration AS duration_s,
    regexp_extract(gameVersion, '^(\d+)\.(\d+)', 0) AS patch,
    queueId AS queue_id,
    gameDuration < getvariable('remake_max_s') AS is_remake
FROM riot_matches
