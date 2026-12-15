-- label: Kills in open games
-- short: OPEN K%
-- description: Share of the player's kills and assists taken while the team's win probability was still between wp_open_min and wp_open_max
-- label.fr: Kills en partie ouverte
-- short.fr: K OUVERT%
-- description.fr: Part des kills et assists du joueur pris tant que la probabilité de victoire de l'équipe restait entre wp_open_min et wp_open_max
-- direction: none
-- unit: %
-- category: impact
-- grain: match
SELECT player_id, match_key, p.role, avg(is_open::INT) AS value
FROM wp_credit c JOIN stg_participants p USING (match_key, player_id)
WHERE involvement IN ('killer', 'assist')
GROUP BY player_id, match_key, p.role
