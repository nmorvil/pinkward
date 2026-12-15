-- label: Solo kills
-- short: SOLO K
-- description: Champion kills with no assistant
-- label.fr: Solo kills
-- short.fr: SOLO K
-- description.fr: Kills de champions sans aucun assistant
-- direction: higher
-- unit: count
-- category: lane
SELECT p.player_id, p.match_key, p.role, count(k.event_id) AS value
FROM stg_participants p
LEFT JOIN stg_kills k
    ON k.match_key = p.match_key AND k.killer_id = p.participant_id AND k.assist_count = 0
GROUP BY p.player_id, p.match_key, p.role
