-- label: Team damage share
-- short: DMG%
-- description: Share of the team's damage dealt to champions
-- label.fr: Part des dégâts de l'équipe
-- short.fr: DMG%
-- description.fr: Part des dégâts de l'équipe infligés aux champions
-- direction: higher
-- unit: %
-- category: combat
SELECT player_id, match_key, role,
    damage_to_champions::DOUBLE / nullif(sum(damage_to_champions) OVER (PARTITION BY match_key, team_id), 0) AS value
FROM stg_participants
WHERE role IS NOT NULL
