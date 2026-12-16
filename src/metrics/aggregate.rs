//! Aggregation of a metric pass: player averages, references, champion metrics, percentiles and periods.

use anyhow::{Context, Result};
use duckdb::Connection;
use std::collections::BTreeMap;
use std::time::Instant;

use super::runs::{player_chunks, player_range, Runs};
use super::sql::{count, score_sql, since, NOW};
use super::state::exists;
use crate::sql::lit;

const PCM_ORDER: &str = "player_id, role, period_days, champion, metric";
const PCG_ORDER: &str = "player_id, role, period_days, champion";

/// Where `aggregate` puts the range of players of a chunk in its query.
const WHO: &str = "/*range*/";

/// The metrics averaged per champion (`player_champion_metric`), and whether the table must be built again in full
/// (the list changed).
pub(super) struct ChampionMetrics {
    pub(super) metrics: Vec<String>,
    pub(super) full: bool,
}

/// Returns the runs of the tables it writes sorted by player.
pub(super) fn aggregate(
    conn: &Connection,
    state: &BTreeMap<String, String>,
    periods: &[u32],
    longest: u32,
    since_us: Option<i64>,
    champions: &ChampionMetrics,
) -> Result<Vec<Runs>> {
    let t = Instant::now();
    // The players whose averages are computed again: those of the new games, and those with a game that left one
    // of the shorter periods between the last aggregation and now.
    let who = match since_us {
        None => String::new(),
        Some(prev) => {
            let crossed: Vec<String> = periods
                .iter()
                .filter(|&&p| p < longest)
                .map(|&p| {
                    let then = format!("make_timestamp({prev}) - INTERVAL '{p} days'");
                    let now = format!("{NOW} - INTERVAL '{p} days'");
                    format!("game_start >= least({then}, {now}) AND game_start < greatest({then}, {now})")
                })
                .collect();
            let crossed = if crossed.is_empty() {
                "false".to_string()
            } else {
                crossed.join(" OR ")
            };
            // ... and those a model keyed by player computed again (their player-grain metrics, their row in
            // `players`).
            let moved = if exists(conn, "_state_moved_player_id") {
                " UNION SELECT player_id FROM _state_moved_player_id"
            } else {
                ""
            };
            conn.execute_batch(&format!(
                "CREATE OR REPLACE TEMP TABLE _agg_players AS
                 SELECT player_id FROM player_games WHERE match_key IN (SELECT match_key FROM _metric_new)
                 UNION SELECT player_id FROM player_games WHERE {crossed}{moved}"
            ))?;
            " AND player_id IN (SELECT player_id FROM _agg_players)".to_string()
        }
    };
    // One row per metric, player, role and period (when the player played in it), from one scan of `metric_values`
    // for every period. Player-grain metrics (no date per game) only exist for the longest period.
    let filtered: Vec<String> = periods
        .iter()
        .map(|&p| {
            let w = since("s.game_start", p, longest);
            format!(
                "count(*) FILTER (WHERE {w}) AS n{p}, avg(v.value) FILTER (WHERE {w}) AS a{p},
                 coalesce(stddev_pop(v.value) FILTER (WHERE {w}), 0) AS s{p}"
            )
        })
        .collect();
    let per_period: Vec<String> = periods
        .iter()
        .map(|&p| {
            format!(
                "SELECT metric, player_id, role, {p}::INTEGER AS period_days, n{p} AS games, a{p} AS avg_value, s{p} AS stddev
                 FROM a WHERE n{p} > 0"
            )
        })
        .collect();
    let select = format!(
        "WITH a AS MATERIALIZED (
             SELECT v.metric, v.player_id, v.role, {}
             FROM metric_values v JOIN _match_start s USING (match_key)
             WHERE true{who}{WHO} GROUP BY v.metric, v.player_id, v.role
         ),
         raw AS (
             {}
             UNION ALL
             SELECT metric, player_id, role, {longest}::INTEGER, games, value, NULL FROM metric_profile WHERE true{who}{WHO}
         )
         SELECT r.metric, r.player_id, r.role, r.period_days, r.games, r.avg_value, r.stddev,
             {} AS score
         FROM raw r JOIN metric_catalog c USING (metric)
         ORDER BY r.player_id, r.period_days, r.metric",
        filtered.join(",\n"),
        per_period.join("\nUNION ALL\n"),
        score_sql("c.direction", "r.avg_value")
    );
    // The start of the games of the players computed again (of every game when they all are): a player's metric
    // values are of their own games.
    let own = if since_us.is_some() {
        " WHERE player_id IN (SELECT player_id FROM _agg_players)"
    } else {
        ""
    };
    conn.execute_batch(&format!(
        "CREATE OR REPLACE TEMP TABLE _match_start AS SELECT match_key, any_value(game_start) AS game_start FROM player_games{own} GROUP BY match_key;",
    ))?;
    if since_us.is_none() {
        // Every player, a range of player ids at a time: one grouping of the whole `metric_values` held every group
        // in memory and ran out of it (at 100,000 games with 4 GB). The ranges follow the sort order, so the table
        // is written sorted, and the zone maps of `metric_values` (sorted by player) skip the other rows.
        let n = player_chunks(count(conn, "metric_values")?);
        for k in 0..n {
            let range = player_range(k, n);
            let sql = select.replace(WHO, &range);
            let stmt = if k == 0 {
                format!("CREATE OR REPLACE TABLE metric_player AS SELECT *, 1::BIGINT AS _run FROM ({sql}) ORDER BY player_id, period_days, metric")
            } else {
                format!("INSERT INTO metric_player SELECT *, 1::BIGINT AS _run FROM ({sql}) ORDER BY player_id, period_days, metric")
            };
            conn.execute_batch(&stmt)
                .context("aggregating metrics by period")?;
        }
    }
    let mut mp_runs = Runs::load(
        conn,
        state,
        "metric_player",
        "player_id, period_days, metric",
    )?;
    if since_us.is_none() {
        mp_runs.reset(conn)?;
    } else {
        conn.execute_batch(
            "DELETE FROM metric_player WHERE player_id IN (SELECT player_id FROM _agg_players)",
        )?;
        let sql = select.replace(WHO, "");
        mp_runs
            .append(conn, &sql, 0)
            .context("aggregating metrics by period")?;
    }
    let moved = if since_us.is_some() {
        count(conn, "_agg_players")?.to_string()
    } else {
        "every".into()
    };
    tracing::info!(
        rows = count(conn, "metric_player")?,
        players = %moved,
        elapsed = ?t.elapsed(),
        "metric_player"
    );

    // Games of every player of `players` per role and champion, for every period (`player_champion_games`), and the
    // averages per champion of the featured match metrics and of the metrics the ratings weigh
    // (`player_champion_metric`): the player sheet's champion pool and the champion ratings rank them in the
    // reference without reading `metric_values`. Like the averages, only the players computed again, unless every
    // one is (or the list of metrics changed).
    let t = Instant::now();
    let min_games = "CAST(coalesce(getvariable('rating_min_games'), 3) AS BIGINT)";
    let pc_counts = periods
        .iter()
        .map(|&p| {
            format!(
                "count(*) FILTER (WHERE {}) AS n{p}",
                since("g.game_start", p, longest)
            )
        })
        .collect::<Vec<_>>()
        .join(",\n        ");
    let avgs = periods
        .iter()
        .map(|&p| {
            format!(
                "avg(v.value) FILTER (WHERE {}) AS a{p}",
                since("g.game_start", p, longest)
            )
        })
        .collect::<Vec<_>>()
        .join(",\n        ");
    let raws = periods
        .iter()
        .map(|&p| {
            format!(
                "SELECT av.metric, av.player_id, av.role, av.champion, {p}::INTEGER AS period_days, c.n{p} AS games, av.a{p} AS avg_value
        FROM av JOIN _pcg c ON c.player_id = av.player_id AND c.role = av.role AND c.champion = av.champion
        WHERE av.a{p} IS NOT NULL AND c.n{p} >= {min_games}"
            )
        })
        .collect::<Vec<_>>()
        .join("\n        UNION ALL\n        ");
    let pcg_rows = periods
        .iter()
        .map(|&p| {
            format!(
                "SELECT player_id, role, champion, {p}::INTEGER AS period_days, n{p} AS games FROM _pcg WHERE n{p} > 0"
            )
        })
        .collect::<Vec<_>>()
        .join("\nUNION ALL\n");
    let incremental = since_us.is_some()
        && !champions.full
        && exists(conn, "player_champion_metric")
        && exists(conn, "player_champion_games");
    let (who, vwho) = if incremental {
        (
            " AND g.player_id IN (SELECT player_id FROM _agg_players)",
            " AND v.player_id IN (SELECT player_id FROM _agg_players)",
        )
    } else {
        ("", "")
    };
    let listed = if champions.metrics.is_empty() {
        "false".to_string()
    } else {
        format!(
            "v.metric IN ({})",
            champions
                .metrics
                .iter()
                .map(|m| lit(m))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    conn.execute_batch(&format!(
        "CREATE OR REPLACE TEMP TABLE _pcg AS
         SELECT g.player_id, g.role, g.champion_name AS champion,
             {pc_counts}
         FROM player_games g
         WHERE g.player_id IN (SELECT player_id FROM players) AND g.role IS NOT NULL AND g.champion_name IS NOT NULL{who}
         GROUP BY ALL"
    ))?;
    let body = format!(
        "WITH av AS (
             SELECT v.metric, v.player_id, v.role, g.champion_name AS champion,
                 {avgs}
             FROM metric_values v
             JOIN (
                 SELECT g.player_id, g.match_key, g.champion_name, g.game_start FROM player_games g
                 SEMI JOIN _pcg c ON c.player_id = g.player_id AND c.role = g.role AND c.champion = g.champion_name
                     AND c.n{longest} >= {min_games}
             ) g ON g.player_id = v.player_id AND g.match_key = v.match_key
             WHERE {listed}{vwho}
             GROUP BY 1,2,3,4
         ),
         raw AS (
             {raws}
         )
         SELECT metric, player_id, role, champion, period_days, games, avg_value FROM raw"
    );
    let (pcm_order, pcg_order) = (PCM_ORDER, PCG_ORDER);
    let mut pcm_runs;
    let mut pcg_runs;
    if incremental {
        // A sorted run per pass, like `metric_player`.
        pcm_runs = Runs::load(conn, state, "player_champion_metric", PCM_ORDER)?;
        pcg_runs = Runs::load(conn, state, "player_champion_games", PCG_ORDER)?;
        conn.execute_batch(
            "DELETE FROM player_champion_metric WHERE player_id IN (SELECT player_id FROM _agg_players);
             DELETE FROM player_champion_games WHERE player_id IN (SELECT player_id FROM _agg_players);",
        )?;
        pcm_runs.append(conn, &body, 0)?;
        pcg_runs.append(conn, &pcg_rows, 0)?;
    } else {
        conn.execute_batch(&format!(
            "CREATE OR REPLACE TABLE player_champion_metric AS SELECT *, 1::BIGINT AS _run FROM ({body}) ORDER BY {pcm_order};
             CREATE OR REPLACE TABLE player_champion_games AS SELECT *, 1::BIGINT AS _run FROM ({pcg_rows}) ORDER BY {pcg_order};"
        ))?;
        pcm_runs = Runs::load(conn, state, "player_champion_metric", PCM_ORDER)?;
        pcg_runs = Runs::load(conn, state, "player_champion_games", PCG_ORDER)?;
        pcm_runs.reset(conn)?;
        pcg_runs.reset(conn)?;
    }
    conn.execute_batch("DROP TABLE _pcg")?;
    tracing::info!(
        rows = count(conn, "player_champion_metric")?,
        elapsed = ?t.elapsed(),
        "player_champion_metric"
    );

    // Like the averages: only the players computed again, unless every one is.
    let t = Instant::now();
    let own_g = if since_us.is_some() {
        " AND g.player_id IN (SELECT player_id FROM _agg_players)"
    } else {
        ""
    };
    let per_period: Vec<String> = periods
        .iter()
        .map(|&p| {
            format!(
                "SELECT g.player_id, {p}::INTEGER AS period_days, count(*) AS games, avg(g.win::INTEGER) AS winrate, mode(g.role ORDER BY g.game_start DESC) AS main_role
                 FROM player_games g WHERE g.player_id IN (SELECT player_id FROM players) AND {}{own_g}
                 GROUP BY g.player_id",
                since("g.game_start", p, longest)
            )
        })
        .collect();
    let per_period = per_period.join("\nUNION ALL\n");
    if since_us.is_none() {
        conn.execute_batch(&format!(
            "CREATE OR REPLACE TABLE player_period AS {per_period} ORDER BY player_id, period_days;
             CREATE OR REPLACE TABLE metric_periods AS SELECT * FROM (VALUES {}) t(period_days);",
            periods
                .iter()
                .map(|p| format!("({p})"))
                .collect::<Vec<_>>()
                .join(", ")
        ))?;
    } else {
        conn.execute_batch(&format!(
            "DELETE FROM player_period WHERE player_id IN (SELECT player_id FROM _agg_players);
             INSERT INTO player_period {per_period} ORDER BY player_id, period_days;"
        ))?;
    }
    conn.execute_batch("DROP TABLE _match_start")?;
    tracing::info!(
        rows = count(conn, "player_period")?,
        elapsed = ?t.elapsed(),
        "player_period"
    );
    Ok(vec![mp_runs, pcm_runs, pcg_runs])
}

/// Ranks the players in their averages (`metric_player`): `metric_reference` and `player_percentiles`. Every
/// player's percentiles move whenever the reference does: this reads every player, however few moved.
pub(super) fn rank(conn: &Connection, periods: &[u32], longest: u32) -> Result<()> {
    // The reference is the sorted distribution of the scores of the players with enough games,
    // stored as distinct scores with the number of references below and equal. A `-infinity`
    // row per group lets an ASOF join find the group's size even for a score below everyone.
    // Every percentile of the pass is the rank of a reference row (a player is ranked only with enough games, so
    // they are part of the reference): the rows are ranked once, by window functions over integer group numbers
    // (`_ref_groups`, numbered in the order the reference is written), and the reference and the percentiles both
    // come from that ranking. A window over the distinct scores and an ASOF join of every percentile, on the
    // names of the groups, cost three times as much at 1,000,000 games (29 s against 10). `grp` is the group's number,
    // for the ASOF joins of the ratings (on an integer, three times faster than on the three names).
    let t = Instant::now();
    conn.execute_batch(
        "CREATE OR REPLACE TEMP TABLE _ref_rows AS
         SELECT metric, role, period_days, player_id, score FROM metric_player
         WHERE games >= coalesce(getvariable('percentile_min_games'), 10) AND role IS NOT NULL AND isfinite(score);
         CREATE OR REPLACE TEMP TABLE _ref_groups AS
         SELECT metric, role, period_days, row_number() OVER (ORDER BY role, period_days, metric) AS g
         FROM (SELECT DISTINCT metric, role, period_days FROM _ref_rows);
         CREATE OR REPLACE TEMP TABLE _ranked AS
         SELECT g, player_id, score, below, CAST(round(le * total) AS BIGINT) - below AS equal, total FROM (
             SELECT x.g, r.player_id, r.score, rank() OVER w - 1 AS below, cume_dist() OVER w AS le,
                 count(*) OVER (PARTITION BY x.g) AS total
             FROM _ref_rows r JOIN _ref_groups x USING (metric, role, period_days)
             WINDOW w AS (PARTITION BY x.g ORDER BY r.score)
         );
         DROP TABLE _ref_rows;
         CREATE OR REPLACE TABLE metric_reference AS
         SELECT x.metric, x.role, x.period_days, r.score, r.below, r.equal, r.total, r.g AS grp FROM (
             SELECT g, score, any_value(below) AS below, any_value(equal) AS equal, any_value(total) AS total
             FROM _ranked GROUP BY g, score
             UNION ALL
             SELECT g, '-infinity'::DOUBLE, 0::BIGINT, 0::BIGINT, any_value(total) FROM _ranked GROUP BY g
         ) r JOIN _ref_groups x USING (g)
         ORDER BY r.g, r.score;",
    )?;
    tracing::info!(
        rows = count(conn, "metric_reference")?,
        elapsed = ?t.elapsed(),
        "metric_reference"
    );

    // The percentiles of a player and role in one row per period, as tenths of a point in the
    // order of the catalog sorted by metric (player-grain metrics, which only exist for the
    // longest period, repeated in the others): a narrow column, so that a page is one cheap lookup.
    // They move for everybody whenever the reference does: they live here only, not in `metric_player`.
    let t = Instant::now();
    // `PERCENTILE_SQL` on a score that is in the reference.
    conn.execute_batch(
        "CREATE OR REPLACE TEMP TABLE _pct AS
         SELECT r.player_id, x.role, x.period_days, x.metric, round(100 * (r.below + 0.5 * r.equal) / r.total, 1) AS percentile
         FROM _ranked r JOIN _ref_groups x USING (g)
         WHERE r.player_id IN (SELECT player_id FROM players);
         DROP TABLE _ranked; DROP TABLE _ref_groups;",
    )?;
    crate::transform::mark("metrics: percentiles ranked");
    let mut sources =
        vec!["SELECT player_id, role, period_days, metric, percentile FROM _pct".to_string()];
    for &p in periods.iter().filter(|&&p| p != longest) {
        sources.push(format!(
            "SELECT x.player_id, x.role, {p}::INTEGER, x.metric, x.percentile FROM _pct x JOIN metric_catalog c USING (metric)
             WHERE c.grain = 'player' AND x.period_days = {longest}"
        ));
    }
    // Every (player, role, period) gets a slot per metric of the catalog, NULL where it has no percentile: the list
    // is aggregated in the catalog's order over that grid (a map of the percentiles read 79 times per row cost 9 s
    // at 1,000,000 games, the grid 2.5 s).
    conn.execute_batch("SET preserve_insertion_order = true")?;
    conn.execute_batch(&format!(
        "CREATE OR REPLACE TEMP TABLE _pct_pos AS
         SELECT t.player_id, t.role, t.period_days, c.pos, CAST(round(10 * t.percentile) AS SMALLINT) AS tenths
         FROM ({}) t(player_id, role, period_days, metric, percentile)
         JOIN (SELECT metric, row_number() OVER (ORDER BY metric) AS pos FROM metric_catalog) c USING (metric);
         CREATE OR REPLACE TABLE player_percentiles AS
         WITH g AS (SELECT DISTINCT player_id, role, period_days FROM _pct_pos)
         SELECT g.player_id, g.role, g.period_days, list(s.tenths ORDER BY c.pos) AS tenths
         FROM g
         CROSS JOIN (SELECT row_number() OVER (ORDER BY metric) AS pos FROM metric_catalog) c
         LEFT JOIN _pct_pos s ON s.player_id = g.player_id AND s.role = g.role AND s.period_days = g.period_days AND s.pos = c.pos
         GROUP BY g.player_id, g.role, g.period_days
         ORDER BY g.player_id, g.period_days;
         DROP TABLE _pct; DROP TABLE _pct_pos;",
        sources.join(" UNION ALL ")
    ))?;
    conn.execute_batch("SET preserve_insertion_order = false")?;
    tracing::info!(
        rows = count(conn, "player_percentiles")?,
        elapsed = ?t.elapsed(),
        "player_percentiles"
    );
    Ok(())
}
