-- label: Team damage taken share
-- short: DT%
-- description: Share of the damage the team took that this player took
-- label.fr: Part des dégâts subis par l'équipe
-- short.fr: DS%
-- description.fr: Part des dégâts subis par l'équipe encaissée par ce joueur
-- direction: none
-- unit: %
-- category: combat
SELECT player_id, match_key, role,
    damage_taken::DOUBLE / nullif(sum(damage_taken) OVER (PARTITION BY match_key, team_id), 0) AS value
FROM stg_participants
WHERE role IS NOT NULL
