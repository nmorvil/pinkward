-- label: First back
-- short: 1ST BACK
-- description: Time of the first back to base (first shop visit after the starting purchases)
-- direction: none
-- unit: s
-- category: lane
SELECT player_id, match_key, role, start_s AS value FROM prof_first_back
