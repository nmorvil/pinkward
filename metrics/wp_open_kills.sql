-- label: Kills in open games
-- short: OPEN K%
-- description: Share of the player's kills and assists taken while the team's win probability was still between wp_open_min and wp_open_max
-- direction: none
-- unit: %
-- category: impact
-- grain: match
SELECT player_id, match_key, p.role, g.open_kills / g.kills AS value
FROM wp_player_game g JOIN stg_participants p USING (match_key, player_id)
WHERE g.kills > 0
