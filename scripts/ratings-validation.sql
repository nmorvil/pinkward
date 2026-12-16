-- Do the ratings predict anything? Run by scripts/ratings-validation.sh on a computed base (see docs/ratings-validation.md).
-- Placeholders filled by the shell script: @SPLIT@ (timestamp), @LEAGUE@ (glob of riot_league Parquet), @OUT@ (dir).
--
-- Everything is recomputed here from metric_values and player_games, window by window, so that nothing a rating uses
-- comes from the games it predicts (the engine's periods slide from "now" and the longest has no bounds).
--   design 'time' : ratings on the games before @SPLIT@, targets on the games after it (same role).
--   design 'lp'   : ratings on the games before the first ranked snapshot of the collection (T0), targets from the
--                   ranked solo snapshots after it (wins, losses, LP), for players with snapshots 12 h apart or more.
--   design 'all'  : every game, to compare with the engine's player_rating and to list the top of each scheme.
-- Players are split in two halves by a hash of player_id: weights are derived on half 0, judged on half 1.

SET memory_limit = '4GB'; SET threads = 4; SET preserve_insertion_order = false;  -- the build machine is shared
SET VARIABLE split = TIMESTAMP '@SPLIT@';
SET VARIABLE min_games = 10;     -- percentile_min_games
SET VARIABLE shrink = 5.0;       -- rating_shrink_games
SET VARIABLE min_target = 10;    -- games after the split needed to judge a player

CREATE TEMP TABLE lg AS
SELECT pw_player_id(puuid) AS player_id, collected_at, wins, losses,
    CASE WHEN tier IN ('CHALLENGER', 'GRANDMASTER', 'MASTER') THEN leaguePoints
         ELSE leaguePoints - 100 * (CASE rank WHEN 'I' THEN 1 WHEN 'II' THEN 2 WHEN 'III' THEN 3 ELSE 4 END)
            - 400 * (CASE tier WHEN 'DIAMOND' THEN 0 WHEN 'EMERALD' THEN 1 WHEN 'PLATINUM' THEN 2 ELSE 3 END) END AS ladder,
    tier
FROM read_parquet('@LEAGUE@', union_by_name = true)
WHERE queueType = 'RANKED_SOLO_5x5' AND tier IN ('CHALLENGER', 'GRANDMASTER', 'MASTER', 'DIAMOND', 'EMERALD', 'PLATINUM');

SET VARIABLE t0 = (SELECT min(collected_at) FROM lg);
CREATE TEMP TABLE first_snap AS SELECT player_id, min(collected_at) AS t0 FROM lg GROUP BY player_id;

CREATE TEMP TABLE lp AS
WITH s AS (
    SELECT player_id,
        arg_min(ladder, collected_at) AS ladder0, arg_min(wins, collected_at) AS w0, arg_min(losses, collected_at) AS l0,
        arg_max(ladder, collected_at) AS ladder1, arg_max(wins, collected_at) AS w1, arg_max(losses, collected_at) AS l1,
        arg_min(tier, collected_at) AS tier0,
        date_diff('minute', min(collected_at), max(collected_at)) / 60.0 AS hours
    FROM lg GROUP BY player_id
)
SELECT player_id, tier0, ladder0, w0 + l0 AS season_games, w0 / (w0 + l0) AS season_wr,
    ladder1 - ladder0 AS d_lp, (w1 - w0) + (l1 - l0) AS d_games, (w1 - w0) / nullif((w1 - w0) + (l1 - l0), 0) AS d_wr, hours
FROM s WHERE hours >= 12;

-- Windows: one row per player, game and (design, window).
CREATE TEMP TABLE g AS
SELECT 'time' AS design, CASE WHEN game_start < getvariable('split') THEN 'A' ELSE 'B' END AS w,
    player_id, match_key, role, win::INTEGER AS win FROM player_games WHERE role IS NOT NULL
UNION ALL
SELECT 'lp', 'A', pg.player_id, pg.match_key, pg.role, pg.win::INTEGER FROM player_games pg
JOIN first_snap f ON f.player_id = pg.player_id
WHERE pg.role IS NOT NULL AND pg.game_start < f.t0
UNION ALL
SELECT 'all', 'A', player_id, match_key, role, win::INTEGER FROM player_games WHERE role IS NOT NULL;

CREATE TEMP TABLE rg AS
SELECT design, w, player_id, role, count(*) AS n, avg(win) AS wr FROM g GROUP BY ALL;
CREATE TEMP TABLE pg AS  -- every role together, and the main role of the window
SELECT design, w, player_id, count(*) AS n, avg(win) AS wr, mode(role) AS main_role FROM g GROUP BY ALL;

-- Average of every oriented match-grain metric per player, role and window, then its percentile among the players
-- with min_games values (the engine's reference, recomputed on the window).
CREATE TEMP TABLE mp AS
SELECT g.design, g.w, v.metric, v.player_id, v.role, count(*) AS n,
    round(CASE any_value(c.direction) WHEN 'lower' THEN -avg(v.value) ELSE avg(v.value) END, 9) AS score
FROM metric_values v
JOIN g ON g.player_id = v.player_id AND g.match_key = v.match_key
JOIN metric_catalog c ON c.metric = v.metric
WHERE c.direction <> 'none' AND c.grain = 'match' AND isfinite(v.value) AND v.role IS NOT NULL
GROUP BY g.design, g.w, v.metric, v.player_id, v.role;

CREATE TEMP TABLE pct AS
SELECT design, w, metric, player_id, role, n, score,
    100 * ((rank() OVER (PARTITION BY design, w, metric, role ORDER BY score) - 1)
        + 0.5 * count(*) OVER (PARTITION BY design, w, metric, role, score))
        / count(*) OVER (PARTITION BY design, w, metric, role) AS pct
FROM mp WHERE n >= getvariable('min_games');

CREATE TEMP TABLE roles AS SELECT DISTINCT role FROM pct;

-- The judged players of the time design: rated window A, enough games in B, same role.
CREATE TEMP TABLE ev AS
SELECT a.player_id, a.role, a.n AS n_a, a.wr AS wr_a, b.n AS n_b, b.wr AS wr_b, pa.wr AS wr_a_all,
    hash(a.player_id) % 4 AS fold, hash(a.player_id) % 2 AS half
FROM rg a JOIN rg b ON b.design = 'time' AND b.w = 'B' AND b.player_id = a.player_id AND b.role = a.role
JOIN pg pa ON pa.design = 'time' AND pa.w = 'A' AND pa.player_id = a.player_id
WHERE a.design = 'time' AND a.w = 'A' AND a.n >= getvariable('min_games') AND b.n >= getvariable('min_target');

-- Per metric and role: stability (window A against window B) and predictive power (window A against the win rate of B),
-- on each half; and how much the metric only follows winning (against the win rate of its own window).
CREATE TEMP TABLE metric_stats AS
SELECT e.fold, pa.role, pa.metric,
    count(*) AS n,
    corr(pa.pct, e.wr_b) AS r_future,
    corr(pa.pct, e.wr_a) AS r_same_window,
    corr(pa.pct, pb.pct) FILTER (WHERE pb.pct IS NOT NULL) AS stability,
    count(pb.pct) AS n_stability
FROM ev e
JOIN pct pa ON pa.design = 'time' AND pa.w = 'A' AND pa.player_id = e.player_id AND pa.role = e.role
LEFT JOIN pct pb ON pb.design = 'time' AND pb.w = 'B' AND pb.player_id = e.player_id AND pb.role = e.role AND pb.metric = pa.metric
GROUP BY ALL;
COPY (SELECT * FROM metric_stats ORDER BY role, metric, fold) TO '@OUT@/metric_stats.csv';

-- Weight schemes: the two files as read, then two proposals derived on half 0 only.
--   pred      : weight = predictive correlation (0 when not positive)
--   pred_stab : weight = predictive correlation x stability (the brief's example)
-- Derivation uses half 0 only (fold 0 and fold 2 of the player hash), judged later on half 1. A metric is kept when
-- its pooled r_future on half 0 clears 2.6 / sqrt(n) and both folds have positive r_future and stability: the second
-- condition removes metrics that only look predictive in one fold, the first removes small-sample noise. The weights
-- are scaled so that the largest is 3, like the hand-written files.
CREATE TEMP TABLE weights AS
WITH files AS (
    SELECT x.rating, r.role, w.metric, w.weight
    FROM (SELECT DISTINCT rating FROM rating_weights) x
    CROSS JOIN roles r
    JOIN rating_weights w ON w.rating = x.rating
        AND (w.role = r.role OR (w.role IS NULL AND NOT EXISTS
            (SELECT 1 FROM rating_weights o WHERE o.rating = x.rating AND o.role = r.role)))
    WHERE w.weight > 0
),
h0 AS (
    SELECT role, metric,
        sum(r_future * (n - 3)) / sum(n - 3) AS r_future,
        sum(stability * (n_stability - 3)) / sum(n_stability - 3) AS stability,
        sum(n) AS n, min(r_future) AS r_min, min(stability) AS s_min
    FROM metric_stats
    WHERE fold IN (0, 2) AND r_future IS NOT NULL AND stability IS NOT NULL AND n_stability > 3
    GROUP BY role, metric HAVING count(*) = 2
),
cand AS (
    SELECT role, metric, r_future, stability FROM h0
    WHERE r_future > 2.6 / sqrt(n) AND r_min > 0 AND stability > 0 AND s_min > 0
),
auto AS (
    SELECT 'pred' AS rating, role, metric, r_future AS weight FROM cand
    UNION ALL SELECT 'pred_stab', role, metric, r_future * stability FROM cand
)
SELECT * FROM files
UNION ALL
SELECT rating, role, metric, round(3 * weight / max(weight) OVER (PARTITION BY rating, role), 2) FROM auto;
COPY (SELECT * FROM weights ORDER BY rating, role, weight DESC) TO '@OUT@/weights.csv';

-- Ratings of every scheme, design and window, as the engine computes them (renormalised mean, coverage >= 0.5,
-- shrinkage towards 50).
CREATE TEMP TABLE rt AS
WITH t AS (SELECT rating, role, sum(weight) AS total FROM weights GROUP BY ALL),
s AS (
    SELECT w.rating, p.design, p.w, p.player_id, p.role,
        sum(w.weight * p.pct) / sum(w.weight) AS raw, sum(w.weight) / any_value(t.total) AS coverage
    FROM weights w
    JOIN pct p ON p.metric = w.metric AND p.role = w.role
    JOIN t ON t.rating = w.rating AND t.role = w.role
    GROUP BY ALL
)
SELECT s.*, r.n, (r.n * s.raw + getvariable('shrink') * 50) / (r.n + getvariable('shrink')) AS score
FROM s JOIN rg r USING (design, w, player_id, role)
WHERE s.coverage >= 0.5;

-- Time design, per player and role: every predictor next to the target.
COPY (
    SELECT e.*, r.rating, r.score
    FROM ev e JOIN rt r ON r.design = 'time' AND r.w = 'A' AND r.player_id = e.player_id AND r.role = e.role
    ORDER BY ALL
) TO '@OUT@/time_eval.csv';

-- LP design: rating of the main role before T0, LP and win rate after it.
COPY (
    SELECT l.*, pa.n AS n_a, pa.wr AS wr_a, pa.main_role AS role, ra.n AS n_role, r.rating, r.score,
        hash(l.player_id) % 2 AS half
    FROM lp l
    JOIN pg pa ON pa.design = 'lp' AND pa.player_id = l.player_id
    JOIN rg ra ON ra.design = 'lp' AND ra.player_id = l.player_id AND ra.role = pa.main_role
    JOIN rt r ON r.design = 'lp' AND r.player_id = l.player_id AND r.role = pa.main_role
    WHERE pa.n >= getvariable('min_games')
    ORDER BY ALL
) TO '@OUT@/lp_eval.csv';

-- All games: our recomputation next to the engine's (longest period), and the scores to compare the tops.
COPY (
    SELECT r.rating, r.role, count(*) AS n, corr(r.score, e.score) AS r_engine, max(abs(r.score - e.score)) AS max_diff
    FROM rt r JOIN player_rating e ON e.rating = r.rating AND e.player_id = r.player_id AND e.role = r.role
        AND e.champion IS NULL AND e.period_days = (SELECT max(period_days) FROM player_rating)
    WHERE r.design = 'all' GROUP BY ALL ORDER BY ALL
) TO '@OUT@/engine_check.csv';
COPY (
    SELECT r.rating, r.role, r.player_id, any_value(p.riot_id) AS riot_id, r.n, r.score, a.wr, l.ladder0 AS ladder
    FROM rt r JOIN rg a ON a.design = 'all' AND a.player_id = r.player_id AND a.role = r.role
    JOIN pg m ON m.design = 'all' AND m.player_id = r.player_id AND m.main_role = r.role
    LEFT JOIN (SELECT player_id, any_value(riot_id) AS riot_id FROM player_games GROUP BY ALL) p ON p.player_id = r.player_id
    LEFT JOIN (SELECT player_id, arg_max(ladder, collected_at) AS ladder0 FROM lg GROUP BY ALL) l ON l.player_id = r.player_id
    WHERE r.design = 'all' AND r.n >= 20
    GROUP BY ALL ORDER BY ALL
) TO '@OUT@/all_scores.csv';
COPY (SELECT getvariable('split') AS split, getvariable('t0') AS t0,
    (SELECT min(game_start) FROM player_games) AS first_game, (SELECT max(game_start) FROM player_games) AS last_game,
    (SELECT count(DISTINCT match_key) FROM player_games) AS games) TO '@OUT@/meta.csv';
