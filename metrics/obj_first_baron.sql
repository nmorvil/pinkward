-- label: First baron
-- short: 1ST BARON
-- description: Whether his team took the first baron of the game (games with a baron only)
-- label.fr: Premier Nashor
-- short.fr: 1ER NASHOR
-- description.fr: Si son équipe a pris le premier Nashor de la partie (parties avec au moins un Nashor)
-- direction: higher
-- unit: %
-- category: objectives
WITH first_baron AS (
    SELECT match_key, arg_min(team_id, ts_ms) AS team_id
    FROM stg_objectives
    WHERE monster_type = 'BARON_NASHOR'
    GROUP BY match_key
)
SELECT p.player_id, p.match_key, p.role, (p.team_id = f.team_id)::int AS value
FROM stg_participants p
JOIN first_baron f USING (match_key)
