-- label: Kill damage share
-- short: KDMG%
-- description: Share of the player's damage to champions dealt to victims in the kill events that killed them
-- label.fr: Part des dégâts en kill
-- short.fr: KDMG%
-- description.fr: Part des dégâts du joueur aux champions infligés aux victimes dans les événements qui les ont tuées
-- direction: higher
-- unit: %
-- category: combat
SELECT player_id, match_key, role,
    kill_damage::DOUBLE / nullif(damage_to_champions, 0) AS value
FROM fight_player_kill_damage
WHERE damage_to_champions > 0
