-- One row per player and game with everything the profile metrics need. role is the player's main role,
-- game_role the one played in that game. Profile metrics are small aggregations of this table.
-- unique_key: player_id
SELECT
    p.player_id, p.match_key, r.role, p.role AS game_role, p.team_id, p.champion_id,
    p.win, p.deaths, p.ended_in_surrender,
    s.session_no, s.session_game_no, s.prev_win,
    c.champion_nth,
    t.lead_at, t.max_lead, t.min_lead
FROM stg_participants p
JOIN prof_main_role r USING (player_id)
JOIN prof_sessions s USING (player_id, match_key)
JOIN prof_champion_games c USING (player_id, match_key)
LEFT JOIN prof_team_lead t USING (match_key, team_id)
