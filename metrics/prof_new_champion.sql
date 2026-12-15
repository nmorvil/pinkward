-- label: New champion penalty
-- short: NEW CHAMP
-- description: Win rate in the first games on a champion minus win rate on the others
-- label.fr: Pénalité nouveau champion
-- short.fr: NOUV. CHAMP
-- description.fr: Taux de victoire sur les premières parties d'un champion moins celui sur les autres
-- direction: higher
-- unit: %
-- category: profile
-- grain: player
SELECT player_id, role,
    avg(win::INTEGER) FILTER (champion_nth <= getvariable('new_champion_games'))
        - avg(win::INTEGER) FILTER (champion_nth > getvariable('new_champion_games')) AS value,
    count(*) AS games
FROM prof_games
GROUP BY player_id, role
