-- label: Top champions share
-- short: TOP3%
-- description: Share of games on the most played champions
-- label.fr: Part des champions favoris
-- short.fr: TOP3%
-- description.fr: Part des parties jouées sur les champions les plus joués
-- direction: none
-- unit: %
-- category: profile
-- grain: player
SELECT player_id, role, sum(share) AS value, any_value(total_games) AS games
FROM prof_champion_pool
WHERE rank <= getvariable('pool_top_n')
GROUP BY player_id, role
