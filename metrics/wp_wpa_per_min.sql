-- label: WPA per minute
-- short: WPA/M
-- description: Win probability added by kills and assists minus deaths, in points per minute
-- label.fr: WPA par minute
-- short.fr: WPA/M
-- description.fr: Probabilité de victoire ajoutée par les kills et assists moins les morts, en points par minute
-- direction: higher
-- unit: pts/min
-- category: impact
-- featured: true
-- grain: match
SELECT p.player_id, p.match_key, p.role,
    100 * coalesce(sum(c.credit), 0) / (p.duration_s / 60.0) AS value
FROM stg_participants p
LEFT JOIN wp_credit c ON c.match_key = p.match_key AND c.player_id = p.player_id
GROUP BY p.player_id, p.match_key, p.role, p.duration_s
