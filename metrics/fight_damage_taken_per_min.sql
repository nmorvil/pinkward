-- label: Damage taken per minute
-- short: DTPM
-- description: Damage taken per minute over the whole game
-- label.fr: Dégâts subis par minute
-- short.fr: DSPM
-- description.fr: Dégâts subis par minute sur toute la partie
-- direction: none
-- unit: /min
-- category: combat
SELECT player_id, match_key, role, damage_taken / (duration_s / 60.0) AS value
FROM stg_participants
WHERE role IS NOT NULL AND duration_s > 0
