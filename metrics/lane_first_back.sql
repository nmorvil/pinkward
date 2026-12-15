-- label: First back
-- short: 1ST BACK
-- description: Time of the first back to base (first shop visit after the starting purchases)
-- label.fr: Premier back
-- short.fr: 1ER BACK
-- description.fr: Moment du premier retour à la base (première visite en boutique après les achats de départ)
-- direction: none
-- unit: s
-- category: lane
SELECT player_id, match_key, role, start_s AS value FROM prof_first_back
