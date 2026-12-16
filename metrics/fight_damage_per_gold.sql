-- label: Damage per gold
-- short: DMG/G
-- description: Damage dealt to champions divided by gold earned
-- direction: higher
-- unit: damage/gold
-- category: combat
SELECT player_id, match_key, role, damage_to_champions::DOUBLE / gold_earned AS value
FROM stg_participants
WHERE role IS NOT NULL AND gold_earned > 0
