//! Reporting tables and history: `player_list` for the API and `_run_stats` for the timings of a pass.

use anyhow::Result;
use duckdb::{params, Connection};
use std::collections::BTreeMap;
use std::time::Instant;

use super::sql::count;
use super::stage::Run;
use crate::db::Db;

/// `player_list`: what the API's list of players reads, one row per player and period, with the player's columns,
/// the percentiles of their main role and its scores of every rating (`scores`: one per rating, in the order of their
/// names, SQL over `player_rating` grouped by player, role and period; `NULL::DOUBLE[]` without ratings): a page is a
/// scan of one table. Joining `player_period` to `players`, the percentiles and the ratings at every request cost 180
/// to 260 ms at 1,000,000 games. Written in full by the ratings stage when the players were ranked again.
///
/// `moved`: only the rows of the players whose averages were computed again since (`_agg_players`; `scores` should be
/// limited to them too), with the percentiles and ratings of the last ranking: their games, win rate, main role and
/// rank stay those of their last games between two rankings.
pub fn player_list(conn: &Connection, scores: &str, moved: bool) -> Result<()> {
    let t = Instant::now();
    let select = format!(
        "SELECT pp.period_days, pp.player_id, p.puuid, p.riot_id, pp.main_role, p.tier, p.rank, p.league_points,
             pp.games, pp.winrate, coalesce(p.tracked, false) AS tracked, pc.tenths, r.scores AS ratings
         FROM player_period pp JOIN players p ON p.player_id = pp.player_id
         LEFT JOIN player_percentiles pc
             ON pc.player_id = pp.player_id AND pc.period_days = pp.period_days AND pc.role = pp.main_role
         LEFT JOIN ({scores}) r(player_id, role, period_days, scores)
             ON r.player_id = pp.player_id AND r.period_days = pp.period_days AND r.role = pp.main_role"
    );
    if moved {
        conn.execute_batch(&format!(
            "DELETE FROM player_list WHERE player_id IN (SELECT player_id FROM _agg_players);
             INSERT INTO player_list {select} WHERE pp.player_id IN (SELECT player_id FROM _agg_players)
             ORDER BY pp.period_days, p.league_points DESC NULLS LAST"
        ))?;
    } else {
        conn.execute_batch(&format!(
            "CREATE OR REPLACE TABLE player_list AS {select} ORDER BY pp.period_days, p.league_points DESC NULLS LAST"
        ))?;
    }
    println!(
        "  player_list: {} rows{} ({:.1?})",
        count(conn, "player_list")?,
        if moved {
            ", the players computed again"
        } else {
            ""
        },
        t.elapsed()
    );
    Ok(())
}

/// Appends the work of a pass to `_run_stats(run_at, model, outcome, ms, rows)` and warns, in the output, about a
/// step that took more than twice the median of its last 10 comparable passes (same kind: from scratch or incremental).
/// Steps that did nothing are not recorded, except the stages (`metrics`, `ratings`), once per pass.
pub fn record_runs(db: &Db, runs: &[Run]) -> Result<Vec<String>> {
    db.with(|conn| {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS _run_stats(run_at TIMESTAMP, model VARCHAR, outcome VARCHAR, ms DOUBLE, rows BIGINT)",
        )?;
        // A noise floor: a step of a few milliseconds is not worth a warning.
        const FLOOR_MS: f64 = 200.0;
        let kind = |outcome: &str| match outcome {
            "appended" => "appended",
            "skipped" => "skipped",
            _ => "full",
        };
        // The last 10 comparable steps of every model, read at once: one query and one transaction per pass.
        let mut past: BTreeMap<(String, String), Vec<f64>> = BTreeMap::new();
        {
            let mut stmt = conn.prepare(
                "SELECT model, k, ms FROM (
                     SELECT model, CASE WHEN outcome IN ('appended', 'skipped') THEN outcome ELSE 'full' END AS k, ms,
                         row_number() OVER (PARTITION BY model, k ORDER BY run_at DESC) AS n
                     FROM _run_stats
                 ) WHERE n <= 10",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, f64>(2)?))
            })?;
            for row in rows {
                let (model, k, ms) = row?;
                past.entry((model, k)).or_default().push(ms);
            }
        }
        let mut warnings = vec![];
        for r in runs {
            let Some(past) = past.get(&(r.model.clone(), kind(r.outcome).to_string())) else {
                continue;
            };
            if past.len() >= 3 && r.ms > FLOOR_MS {
                let mut sorted = past.clone();
                sorted.sort_by(|a, b| a.total_cmp(b));
                let median = (sorted[(sorted.len() - 1) / 2] + sorted[sorted.len() / 2]) / 2.0;
                if r.ms > 2.0 * median {
                    let line = format!(
                        "  warning: {} took {:.1} s ({}), {:.1}x the median of its last {} comparable passes ({:.1} s)",
                        r.model,
                        r.ms / 1000.0,
                        r.outcome,
                        r.ms / median.max(1.0),
                        past.len(),
                        median / 1000.0
                    );
                    println!("{line}");
                    warnings.push(line);
                }
            }
        }
        crate::db::transaction(conn, || -> Result<()> {
            let mut stmt = conn.prepare(
                "INSERT INTO _run_stats VALUES (get_current_timestamp()::TIMESTAMP, ?, ?, ?, ?)",
            )?;
            for r in runs {
                stmt.execute(params![r.model, r.outcome, r.ms, r.rows])?;
            }
            conn.execute_batch(
                "DELETE FROM _run_stats WHERE run_at < get_current_timestamp()::TIMESTAMP - INTERVAL 90 DAYS",
            )?;
            Ok(())
        })?;
        Ok(warnings)
    })
}
