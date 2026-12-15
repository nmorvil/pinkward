-- label: K+A diff before 15
-- short: KAD@15
-- description: Kills + assists minus lane opponent's, before 15:00 (bot lane compared as a duo)
-- label.fr: Écart de K+A avant 15
-- short.fr: KAD@15
-- description.fr: Kills + assists moins ceux de l'adversaire de lane, avant 15:00 (la bot lane est comparée en duo)
-- direction: higher
-- unit: count
-- category: lane
SELECT player_id, match_key, role, ka_diff AS value FROM lane_minute_diff WHERE minute = 15
