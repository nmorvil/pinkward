-- One row per player and match: damage dealt to champions in kill events, the team's kills the player damaged
-- the victim in, and the team's kills. Player damage is the sum of the sources of victimDamageReceived (see
-- stg_kill_damage, which keeps one row per source).
-- unique_key: match_key
-- The sources are summed per kill and player before any join (a kill has dozens of them), and the kills are found by
-- match_key through stg_matches: joining every source row to the participants on Riot's string, or computing
-- pw_match_key on each of them, made the model twice as slow (300,000 games: 28 → 16 s).
WITH d AS (
    SELECT match_id, minute * 100000 + event_index AS event_id, participantId AS participant_id,
        sum(coalesce(physicalDamage, 0) + coalesce(magicDamage, 0) + coalesce(trueDamage, 0)) AS damage,
        bool_or(coalesce(physicalDamage, 0) + coalesce(magicDamage, 0) + coalesce(trueDamage, 0) > 0) AS hit
    FROM riot_kill_damage
    WHERE direction = 'victimDamageReceived' AND participantId > 0
    GROUP BY ALL
),
-- the damage of a player of the killer's team (killer_team_id), on kills by a player
agg AS (
    SELECT k.match_key, d.participant_id, k.killer_team_id,
        sum(d.damage) AS kill_damage, count(*) FILTER (WHERE d.hit) AS damaging_kills
    FROM d
    JOIN stg_matches m ON m.match_id = d.match_id
    JOIN stg_kills k ON k.match_key = m.match_key AND k.event_id = d.event_id
    WHERE k.killer_id > 0
    GROUP BY ALL
)
SELECT
    p.match_key, p.player_id, p.role, p.duration_s, p.damage_to_champions,
    coalesce(a.kill_damage, 0) AS kill_damage,
    coalesce(a.damaging_kills, 0) AS damaging_kills,
    sum(p.kills) OVER (PARTITION BY p.match_key, p.team_id) AS team_kills
FROM stg_participants p
LEFT JOIN agg a ON a.match_key = p.match_key AND a.participant_id = p.participant_id AND a.killer_team_id = p.team_id
WHERE p.role IS NOT NULL
