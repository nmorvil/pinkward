-- label: Kill damage participation
-- short: KDMG KP
-- description: Share of the team's kills where the player dealt damage to the victim
-- label.fr: Participation aux kills par dégâts
-- short.fr: KDMG KP
-- description.fr: Part des kills de l'équipe où le joueur a infligé des dégâts à la victime
-- direction: higher
-- unit: %
-- category: combat
SELECT player_id, match_key, role,
    damaging_kills::DOUBLE / nullif(team_kills, 0) AS value
FROM fight_player_kill_damage
WHERE team_kills > 0
