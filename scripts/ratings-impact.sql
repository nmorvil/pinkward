-- Impact study: is WPA a good individual target, what it misses, and how the ratings predict future WPA.
-- Run by scripts/ratings-impact.sh on a computed base (see docs/ratings-impact.md). wp_states and wp_events are
-- created as temp views by the shell script from transforms/wp/. Placeholders: @SPLIT@, @OUT@.

SET memory_limit = '4GB'; SET threads = 4; SET preserve_insertion_order = false;
SET VARIABLE split = TIMESTAMP '@SPLIT@';
SET VARIABLE min_games = 10;     -- percentile_min_games
SET VARIABLE min_target = 10;    -- games after the split needed to judge a player
SET VARIABLE shrink = 5.0;       -- rating_shrink_games

-- ---------------------------------------------------------------------------------------------------------------
-- Player-games, windows A (before the split) and B (after), with the WPA metric and its kill credit components.
-- ---------------------------------------------------------------------------------------------------------------
CREATE TEMP TABLE g AS
SELECT CASE WHEN game_start < getvariable('split') THEN 'A' ELSE 'B' END AS w,
    player_id, match_key, team_id, role, win::INTEGER AS win
FROM player_games WHERE role IS NOT NULL;

CREATE TEMP TABLE wc AS
SELECT match_key, player_id,
    sum(credit) FILTER (involvement = 'killer') * 100 AS killer_pts,
    sum(credit) FILTER (involvement = 'assist') * 100 AS assist_pts,
    sum(credit) FILTER (involvement = 'victim') * 100 AS death_pts
FROM wp_credit GROUP BY 1, 2;

CREATE TEMP TABLE wpa_game AS
SELECT g.player_id, g.match_key, g.team_id, g.role, g.w, g.win,
    v.value AS wpa,
    coalesce(wc.killer_pts, 0) AS killer_pts,
    coalesce(wc.assist_pts, 0) AS assist_pts,
    coalesce(wc.death_pts, 0) AS death_pts
FROM g
JOIN metric_values v ON v.metric = 'wp_wpa_per_min' AND v.player_id = g.player_id AND v.match_key = g.match_key
LEFT JOIN wc ON wc.match_key = g.match_key AND wc.player_id = g.player_id;

COPY (
    SELECT role, count(*) AS games, count(DISTINCT player_id) AS players,
        round(avg(wpa), 3) AS mean_wpa, round(stddev(wpa), 3) AS sd_wpa, round(median(wpa), 3) AS median_wpa,
        round(avg(CASE WHEN wpa < 0 THEN 1 ELSE 0 END), 3) AS negative_frac,
        round(avg(CASE WHEN wpa = 0 THEN 1 ELSE 0 END), 3) AS zero_frac,
        round(avg(killer_pts), 2) AS killer_pts, round(avg(assist_pts), 2) AS assist_pts,
        round(avg(death_pts), 2) AS death_pts
    FROM wpa_game GROUP BY 1 ORDER BY 1
) TO '@OUT@/wpa_props.csv';

-- ---------------------------------------------------------------------------------------------------------------
-- Event value by kind (what the current credit leaves unattributed, and where the model's value sits).
-- ---------------------------------------------------------------------------------------------------------------
COPY (
    SELECT kind, count(*) AS n,
        round(sum(abs(wpa)) * 100 / 1e6, 2) AS sum_abs_M,
        round(sum(greatest(wpa, 0)) * 100 / 1e6, 2) AS sum_pos_M,
        round(avg(abs(wpa)) * 100, 2) AS mean_abs_pts, round(avg(wpa) * 100, 2) AS mean_pts,
        round(avg(CASE WHEN actor_player_id IS NOT NULL THEN 1 ELSE 0 END), 3) AS actor_frac,
        round(avg(len(assist_ids)), 2) AS assists,
        round(avg(CASE WHEN len(assist_ids) > 0 THEN 1 ELSE 0 END), 3) AS assist_frac,
        (kind = 'kill') AS credited
    FROM wp_events GROUP BY 1 ORDER BY sum_abs_M DESC
) TO '@OUT@/event_kinds.csv';

-- ---------------------------------------------------------------------------------------------------------------
-- Grid per player and role, and the window statistics (WPA, win rate).
-- ---------------------------------------------------------------------------------------------------------------
CREATE TEMP TABLE pw AS
SELECT player_id, role, w, count(*) AS n, avg(win) AS wr, avg(wpa) AS wpa
FROM wpa_game GROUP BY ALL;

CREATE TEMP TABLE ev AS
SELECT a.player_id, a.role, a.n AS n_a, a.wr AS wr_a, a.wpa AS wpa_a,
    b.n AS n_b, b.wr AS wr_b, b.wpa AS wpa_b,
    hash(a.player_id) % 4 AS fold, hash(a.player_id) % 2 AS half
FROM pw a JOIN pw b ON b.player_id = a.player_id AND b.role = a.role AND b.w = 'B'
WHERE a.w = 'A' AND a.n >= getvariable('min_games') AND b.n >= getvariable('min_target');

COPY (
    SELECT role, count(*) AS players, round(corr(wpa_a, wpa_b), 3) AS r_wpa,
        round(corr(wr_a, wr_b), 3) AS r_wr, round(avg(wpa_a), 2) AS mean_wpa_a, round(avg(wpa_b), 2) AS mean_wpa_b,
        round(avg(wr_a), 3) AS wr_a, round(avg(wr_b), 3) AS wr_b
    FROM ev GROUP BY 1 ORDER BY 1
) TO '@OUT@/target_stats.csv';

-- Split-half reliability inside each window (a game's half is the parity of its match hash).
CREATE TEMP TABLE ph AS
SELECT w, player_id, role, hash(match_key) % 2 AS h, count(*) AS n, avg(wpa) AS wpa, avg(win) AS wr
FROM wpa_game GROUP BY ALL;

CREATE TEMP TABLE pht AS
SELECT w, player_id, role,
    sum(n) FILTER (h = 0) AS n0, sum(n) FILTER (h = 1) AS n1,
    sum(n * wpa) FILTER (h = 0) / nullif(sum(n) FILTER (h = 0), 0) AS wpa0,
    sum(n * wpa) FILTER (h = 1) / nullif(sum(n) FILTER (h = 1), 0) AS wpa1,
    sum(n * wr) FILTER (h = 0) / nullif(sum(n) FILTER (h = 0), 0) AS wr0,
    sum(n * wr) FILTER (h = 1) / nullif(sum(n) FILTER (h = 1), 0) AS wr1
FROM ph GROUP BY ALL;

COPY (
    SELECT w, role, count(*) AS players,
        round(corr(wpa0, wpa1), 3) AS split_wpa, round(corr(wr0, wr1), 3) AS split_wr
    FROM pht WHERE n0 + n1 >= getvariable('min_games') AND n0 >= 3 AND n1 >= 3 GROUP BY 1, 2 ORDER BY 1, 2
) TO '@OUT@/reliability.csv';

-- ---------------------------------------------------------------------------------------------------------------
-- Independence from teammates: same-game teammate WPA and leave-one-out (other games) teammate quality.
-- ---------------------------------------------------------------------------------------------------------------
CREATE TEMP TABLE pt AS
SELECT player_id, count(*) AS n, sum(wpa) AS sw FROM wpa_game GROUP BY 1;

CREATE TEMP TABLE pg_mate AS
SELECT p.*,
    (sum(p.wpa) OVER w - p.wpa) / nullif(count(*) OVER w - 1, 0) AS mate_wpa,
    (sum(CASE WHEN t.n > 1 THEN (t.sw - p.wpa) / (t.n - 1) END) OVER w
        - CASE WHEN t.n > 1 THEN (t.sw - p.wpa) / (t.n - 1) END)
        / nullif(count(CASE WHEN t.n > 1 THEN 1 END) OVER w - CASE WHEN t.n > 1 THEN 1 ELSE 0 END, 0) AS mate_loo
FROM wpa_game p JOIN pt t USING (player_id)
WINDOW w AS (PARTITION BY p.match_key, p.team_id);

CREATE TEMP TABLE pm AS
SELECT player_id, role, avg(wpa) AS awpa, avg(win) AS awin, avg(mate_wpa) AS amate_wpa, avg(mate_loo) AS amate_loo
FROM pg_mate GROUP BY 1, 2;

COPY (
    SELECT p.role, count(*) AS n,
        round(corr(p.wpa, p.mate_wpa), 3) AS r_wpa_mate_same,
        round(corr(p.win, p.mate_wpa), 3) AS r_win_mate_same,
        round(corr(p.wpa, p.mate_loo), 3) AS r_wpa_mate_loo,
        round(corr(p.win, p.mate_loo), 3) AS r_win_mate_loo,
        round(corr(p.wpa - m.awpa, p.mate_loo - m.amate_loo), 3) AS r_within_wpa_mate_loo,
        round(corr(p.win - m.awin, p.mate_loo - m.amate_loo), 3) AS r_within_win_mate_loo
    FROM pg_mate p JOIN pm m ON m.player_id = p.player_id AND m.role = p.role
    WHERE p.mate_loo IS NOT NULL GROUP BY 1 ORDER BY 1
) TO '@OUT@/teammate_corr.csv';

CREATE TEMP TABLE pmate AS
SELECT *, ntile(4) OVER (PARTITION BY role ORDER BY mate_loo) AS q
FROM pg_mate WHERE mate_loo IS NOT NULL;

COPY (
    SELECT role, q, count(*) AS games, count(DISTINCT player_id) AS players,
        round(avg(wpa), 3) AS mean_wpa, round(avg(win), 3) AS winrate
    FROM pmate GROUP BY 1, 2 ORDER BY 1, 2
) TO '@OUT@/mate_quartile.csv';

CREATE TEMP TABLE pstrong AS
SELECT role, player_id,
    avg(wpa) FILTER (q >= 3) AS wpa_strong, avg(wpa) FILTER (q <= 2) AS wpa_weak,
    avg(win) FILTER (q >= 3) AS wr_strong, avg(win) FILTER (q <= 2) AS wr_weak
FROM pmate GROUP BY 1, 2
HAVING count(*) FILTER (q >= 3) >= 5 AND count(*) FILTER (q <= 2) >= 5;

COPY (
    SELECT role, count(*) AS players, round(avg(wpa_strong - wpa_weak), 3) AS d_wpa,
        round(avg(wr_strong - wr_weak), 3) AS d_wr
    FROM pstrong GROUP BY 1 ORDER BY 1
) TO '@OUT@/teammate_diff.csv';

-- ---------------------------------------------------------------------------------------------------------------
-- What WPA misses: correlation with the other metrics on the same games, and event-free games.
-- ---------------------------------------------------------------------------------------------------------------
COPY (
    SELECT v.role, v.metric, count(*) AS n,
        round(corr(w.wpa, CASE c.direction WHEN 'lower' THEN -v.value ELSE v.value END), 3) AS r_wpa,
        round(corr(w.win, CASE c.direction WHEN 'lower' THEN -v.value ELSE v.value END), 3) AS r_win
    FROM wpa_game w
    JOIN metric_values v ON v.player_id = w.player_id AND v.match_key = w.match_key AND v.role = w.role
    JOIN metric_catalog c ON c.metric = v.metric
    WHERE v.metric <> 'wp_wpa_per_min' AND c.grain = 'match' AND c.direction <> 'none' AND isfinite(v.value)
    GROUP BY 1, 2
) TO '@OUT@/metric_wpa_corr.csv';

CREATE TEMP TABLE extras AS
SELECT player_id, match_key,
    max(value) FILTER (metric = 'gold_diff_15') AS gold15,
    max(value) FILTER (metric = 'lane_xp_diff_15') AS xp15,
    max(value) FILTER (metric = 'fight_damage_per_min') AS dmg_pm,
    max(value) FILTER (metric = 'vis_wards_per_min') AS wpm,
    max(value) FILTER (metric = 'kill_participation') AS kp
FROM metric_values
WHERE metric IN ('gold_diff_15', 'lane_xp_diff_15', 'fight_damage_per_min', 'vis_wards_per_min', 'kill_participation')
GROUP BY 1, 2;

COPY (
    SELECT w.role, count(*) AS games,
        round(avg(CASE WHEN w.wpa = 0 THEN 1 ELSE 0 END), 3) AS zero_share,
        round(avg(e.gold15) FILTER (WHERE w.wpa = 0), 1) AS gold15_zero,
        round(avg(e.gold15) FILTER (WHERE w.wpa <> 0), 1) AS gold15_nonzero,
        round(avg(e.xp15) FILTER (WHERE w.wpa = 0), 1) AS xp15_zero,
        round(avg(e.dmg_pm) FILTER (WHERE w.wpa = 0), 0) AS dmg_zero,
        round(avg(e.dmg_pm) FILTER (WHERE w.wpa <> 0), 0) AS dmg_nonzero,
        round(avg(e.wpm) FILTER (WHERE w.wpa = 0), 1) AS wpm_zero,
        round(avg(e.wpm) FILTER (WHERE w.wpa <> 0), 1) AS wpm_nonzero
    FROM wpa_game w LEFT JOIN extras e ON e.player_id = w.player_id AND e.match_key = w.match_key
    GROUP BY 1 ORDER BY 1
) TO '@OUT@/miss_zero.csv';

-- ---------------------------------------------------------------------------------------------------------------
-- Percentiles of every oriented match-grain metric per role and window, as the engine computes them.
-- ---------------------------------------------------------------------------------------------------------------
CREATE TEMP TABLE mp AS
SELECT g.w, v.metric, v.player_id, v.role, count(*) AS n,
    round(CASE any_value(c.direction) WHEN 'lower' THEN -avg(v.value) ELSE avg(v.value) END, 9) AS score
FROM metric_values v
JOIN g ON g.player_id = v.player_id AND g.match_key = v.match_key
JOIN metric_catalog c ON c.metric = v.metric
WHERE c.direction <> 'none' AND c.grain = 'match' AND isfinite(v.value) AND v.role IS NOT NULL
GROUP BY ALL;

CREATE TEMP TABLE pct AS
SELECT w, metric, player_id, role, n, score,
    100 * ((rank() OVER (PARTITION BY w, metric, role ORDER BY score) - 1)
        + 0.5 * count(*) OVER (PARTITION BY w, metric, role, score))
        / count(*) OVER (PARTITION BY w, metric, role) AS pct
FROM mp WHERE n >= getvariable('min_games');

CREATE TEMP TABLE metric_stats AS
SELECT e.fold, pa.role, pa.metric, count(*) AS n,
    corr(pa.pct, e.wpa_b) AS r_future_wpa,
    corr(pa.pct, e.wpa_a) AS r_same_wpa,
    corr(pa.pct, e.wr_b) AS r_future_wr,
    corr(pa.pct, e.wr_a) AS r_same_wr,
    corr(pa.pct, pb.pct) FILTER (WHERE pb.pct IS NOT NULL) AS stability,
    count(pb.pct) AS n_stability
FROM ev e
JOIN pct pa ON pa.w = 'A' AND pa.player_id = e.player_id AND pa.role = e.role
LEFT JOIN pct pb ON pb.w = 'B' AND pb.player_id = e.player_id AND pb.role = e.role AND pb.metric = pa.metric
GROUP BY ALL;

COPY (SELECT * FROM metric_stats ORDER BY role, metric, fold) TO '@OUT@/metric_stats.csv';

-- ---------------------------------------------------------------------------------------------------------------
-- Weight schemes: the two files as read, a WPA-only impact rating, and automatic weights derived on half 0.
-- ---------------------------------------------------------------------------------------------------------------
CREATE TEMP TABLE roles AS SELECT DISTINCT role FROM pct;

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
        sum(r_future_wpa * (n - 3)) / sum(n - 3) AS r_future_wpa,
        sum(stability * (n_stability - 3)) / sum(n_stability - 3) AS stability,
        sum(n) AS n, min(r_future_wpa) AS r_min, min(stability) AS s_min
    FROM metric_stats
    WHERE fold IN (0, 2) AND r_future_wpa IS NOT NULL AND stability IS NOT NULL AND n_stability > 3
    GROUP BY role, metric HAVING count(*) = 2
),
cand AS (
    SELECT role, metric, r_future_wpa, stability FROM h0
    WHERE r_future_wpa > 2.6 / sqrt(n) AND r_min > 0 AND stability > 0 AND s_min > 0
),
auto AS (
    SELECT 'imp_auto' AS rating, role, metric, r_future_wpa AS weight FROM cand
    UNION ALL SELECT 'imp_auto_stab', role, metric, r_future_wpa * stability FROM cand
)
SELECT * FROM files
UNION ALL
SELECT rating, role, metric, round(3 * weight / max(weight) OVER (PARTITION BY rating, role), 2) FROM auto
UNION ALL
SELECT 'wpa_only', role, 'wp_wpa_per_min', 1 FROM roles;

COPY (SELECT * FROM weights ORDER BY rating, role, weight DESC) TO '@OUT@/weights.csv';

CREATE TEMP TABLE rt AS
WITH t AS (SELECT rating, role, sum(weight) AS total FROM weights GROUP BY ALL),
s AS (
    SELECT w.rating, p.w, p.player_id, p.role,
        sum(w.weight * p.pct) / sum(w.weight) AS raw, sum(w.weight) / any_value(t.total) AS coverage
    FROM weights w
    JOIN pct p ON p.metric = w.metric AND p.role = w.role
    JOIN t ON t.rating = w.rating AND t.role = w.role
    GROUP BY ALL
)
SELECT s.*, p.n, (p.n * s.raw + getvariable('shrink') * 50) / (p.n + getvariable('shrink')) AS score
FROM s JOIN pw p ON p.w = s.w AND p.player_id = s.player_id AND p.role = s.role
WHERE s.coverage >= 0.5;

COPY (
    SELECT e.*, r.rating, r.score
    FROM ev e JOIN rt r ON r.w = 'A' AND r.player_id = e.player_id AND r.role = e.role
    ORDER BY ALL
) TO '@OUT@/time_eval.csv';

-- ---------------------------------------------------------------------------------------------------------------
-- Attribution variants: share of kills and non-kill events, measured by stability and future win rate.
-- ---------------------------------------------------------------------------------------------------------------
CREATE TEMP TABLE nonk AS
SELECT match_key, kind, team, wpa, actor_player_id, assist_ids FROM wp_events WHERE kind <> 'kill';

CREATE TEMP TABLE kn AS
SELECT match_key, event_id, count(*) FILTER (involvement = 'assist') AS n_assist FROM wp_credit GROUP BY 1, 2;

CREATE TEMP TABLE kvar AS
WITH c AS (
    SELECT k.match_key, k.player_id, k.involvement, k.wpa, n.n_assist
    FROM wp_credit k JOIN kn n USING (match_key, event_id)
)
SELECT match_key, player_id,
    sum(CASE WHEN involvement = 'victim' THEN -wpa ELSE CASE involvement WHEN 'killer' THEN CASE WHEN n_assist = 0 THEN 1.0 ELSE 0.5 END ELSE 0.5 / n_assist END * wpa END) AS cur,
    sum(CASE WHEN involvement = 'victim' THEN -0.5 * wpa ELSE CASE involvement WHEN 'killer' THEN CASE WHEN n_assist = 0 THEN 1.0 ELSE 0.5 END ELSE 0.5 / n_assist END * wpa END) AS v05,
    sum(CASE WHEN involvement = 'victim' THEN -0.75 * wpa ELSE CASE involvement WHEN 'killer' THEN CASE WHEN n_assist = 0 THEN 1.0 ELSE 0.5 END ELSE 0.5 / n_assist END * wpa END) AS v075,
    sum(CASE WHEN involvement = 'victim' THEN -wpa ELSE CASE involvement WHEN 'killer' THEN CASE WHEN n_assist = 0 THEN 1.0 ELSE 0.35 END ELSE 0.65 / n_assist END * wpa END) AS k035,
    sum(CASE WHEN involvement = 'victim' THEN -wpa ELSE CASE involvement WHEN 'killer' THEN CASE WHEN n_assist = 0 THEN 1.0 ELSE 0.65 END ELSE 0.35 / n_assist END * wpa END) AS k065,
    sum(CASE WHEN involvement = 'victim' THEN -wpa ELSE 1.0 / (1 + n_assist) * wpa END) AS eq,
    sum(CASE WHEN involvement = 'victim' THEN 0 ELSE CASE involvement WHEN 'killer' THEN CASE WHEN n_assist = 0 THEN 1.0 ELSE 0.5 END ELSE 0.5 / n_assist END * wpa END) AS no_death
FROM c GROUP BY 1, 2;

CREATE TEMP TABLE actc AS
SELECT match_key, actor_player_id AS player_id, sum(wpa) AS act
FROM nonk WHERE actor_player_id IS NOT NULL GROUP BY 1, 2;

CREATE TEMP TABLE aac AS
WITH parts AS (
    SELECT match_key, actor_player_id AS player_id, wpa,
        CASE WHEN len(assist_ids) = 0 THEN 1.0 ELSE 0.5 END AS share
    FROM nonk WHERE actor_player_id IS NOT NULL
    UNION ALL
    SELECT e.match_key, p.player_id, e.wpa,
        CASE WHEN e.actor_player_id IS NOT NULL THEN 0.5 / len(e.assist_ids) ELSE 1.0 / len(e.assist_ids) END
    FROM nonk e, UNNEST(e.assist_ids) AS t(aid)
    JOIN stg_participants p ON p.match_key = e.match_key AND p.participant_id = t.aid
    WHERE len(e.assist_ids) > 0
)
SELECT match_key, player_id, sum(share * wpa) AS aa FROM parts GROUP BY 1, 2;

CREATE TEMP TABLE teamc AS
SELECT e.match_key, p.player_id, sum(e.wpa / 5) AS team
FROM nonk e JOIN stg_participants p ON p.match_key = e.match_key AND p.team_id = e.team
WHERE p.role IS NOT NULL
GROUP BY 1, 2;

CREATE TEMP TABLE sc AS
SELECT g.player_id, g.match_key, g.role,
    CASE WHEN g.game_start < getvariable('split') THEN 'A' ELSE 'B' END AS w, g.win::INTEGER AS win, sp.duration_s,
    6000.0 * coalesce(k.cur, 0) / sp.duration_s AS cur,
    6000.0 * coalesce(k.v05, 0) / sp.duration_s AS v05,
    6000.0 * coalesce(k.v075, 0) / sp.duration_s AS v075,
    6000.0 * coalesce(k.k035, 0) / sp.duration_s AS k035,
    6000.0 * coalesce(k.k065, 0) / sp.duration_s AS k065,
    6000.0 * coalesce(k.eq, 0) / sp.duration_s AS eq,
    6000.0 * coalesce(k.no_death, 0) / sp.duration_s AS no_death,
    6000.0 * (coalesce(k.cur, 0) + coalesce(ac.act, 0)) / sp.duration_s AS act,
    6000.0 * (coalesce(k.cur, 0) + coalesce(aa.aa, 0)) / sp.duration_s AS aa,
    6000.0 * (coalesce(k.cur, 0) + coalesce(tc.team, 0)) / sp.duration_s AS team
FROM player_games g
JOIN stg_participants sp ON sp.match_key = g.match_key AND sp.player_id = g.player_id
LEFT JOIN kvar k ON k.match_key = g.match_key AND k.player_id = g.player_id
LEFT JOIN actc ac ON ac.match_key = g.match_key AND ac.player_id = g.player_id
LEFT JOIN aac aa ON aa.match_key = g.match_key AND aa.player_id = g.player_id
LEFT JOIN teamc tc ON tc.match_key = g.match_key AND tc.player_id = g.player_id
WHERE g.role IS NOT NULL;

CREATE TEMP TABLE scr AS
SELECT player_id, role, w, count(*) AS n, avg(win) AS wr,
    avg(cur) AS cur, avg(v05) AS v05, avg(v075) AS v075, avg(k035) AS k035, avg(k065) AS k065,
    avg(eq) AS eq, avg(no_death) AS no_death, avg(act) AS act, avg(aa) AS aa, avg(team) AS team
FROM sc GROUP BY ALL;

CREATE TEMP TABLE sc_eval AS
SELECT a.role,
    corr(a.cur, b.cur) AS cur_s, corr(a.cur, b.wr) AS cur_f,
    corr(a.v05, b.v05) AS v05_s, corr(a.v05, b.wr) AS v05_f,
    corr(a.v075, b.v075) AS v075_s, corr(a.v075, b.wr) AS v075_f,
    corr(a.k035, b.k035) AS k035_s, corr(a.k035, b.wr) AS k035_f,
    corr(a.k065, b.k065) AS k065_s, corr(a.k065, b.wr) AS k065_f,
    corr(a.eq, b.eq) AS eq_s, corr(a.eq, b.wr) AS eq_f,
    corr(a.no_death, b.no_death) AS no_death_s, corr(a.no_death, b.wr) AS no_death_f,
    corr(a.act, b.act) AS act_s, corr(a.act, b.wr) AS act_f,
    corr(a.aa, b.aa) AS aa_s, corr(a.aa, b.wr) AS aa_f,
    corr(a.team, b.team) AS team_s, corr(a.team, b.wr) AS team_f
FROM scr a JOIN scr b ON b.player_id = a.player_id AND b.role = a.role AND b.w = 'B'
WHERE a.w = 'A' AND a.n >= getvariable('min_games') AND b.n >= getvariable('min_target')
GROUP BY 1;

COPY (SELECT * FROM sc_eval ORDER BY role) TO '@OUT@/attribution.csv';

-- Metadata of the run.
COPY (
    SELECT getvariable('split') AS split,
        (SELECT min(game_start) FROM player_games) AS first_game,
        (SELECT max(game_start) FROM player_games) AS last_game,
        (SELECT count(*) FROM stg_matches) AS matches,
        (SELECT count(*) FROM stg_matches WHERE is_remake) AS remakes,
        (SELECT count(*) FROM player_games) AS player_games,
        (SELECT count(DISTINCT player_id) FROM player_games) AS players,
        (SELECT count(*) FROM ev) AS judged_players_roles
) TO '@OUT@/meta.csv';
