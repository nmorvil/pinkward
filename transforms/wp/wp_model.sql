-- fit: logistic
-- target: win
-- keys: match_key, event_id, ts_ms, kind, team, state
-- l2: 1.0
-- refit_growth: 0.25
-- max_rows: 4000000
-- Win probability of team 100 from the state right after each event. Every other numeric column of wp_states is a variable.
-- Every match gives many correlated rows, so a share of whole matches (by a hash of Riot's match id) is held out
-- (wp_holdout_mod) and scores the model:
-- see wp_model_quality (split = 'valid').
SELECT *, (hash(pw_match_id(match_key)) % getvariable('wp_holdout_mod') = 0)::INT AS holdout
FROM wp_states
WHERE state = 'after'
