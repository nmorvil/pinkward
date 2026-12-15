-- label: XP diff at 15
-- short: XPD@15
-- description: Player XP minus lane opponent XP at 15:00 (bot lane compared as a duo)
-- label.fr: Écart d'XP à 15
-- short.fr: XPD@15
-- description.fr: XP du joueur moins XP de son adversaire de lane à 15:00 (la bot lane est comparée en duo)
-- direction: higher
-- unit: XP
-- category: lane
SELECT player_id, match_key, role, xp_diff AS value FROM lane_minute_diff WHERE minute = 15
