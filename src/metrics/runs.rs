//! Sorted runs (`_run`) of the tables keyed by player: chunking by player id, loading, appending
//! and merging runs, and migrating old tables.

use anyhow::Result;
use duckdb::Connection;
use std::collections::BTreeMap;

use super::sql::count;
use super::state::{exists, has_column};

/// Rows sorted, or aggregated, at once when a table keyed by player is written in full: beyond, it is done a range of
/// player ids at a time (`player_range`), in sort order.
pub(super) const PLAYER_CHUNK_ROWS: i64 = 15_000_000;

/// The `k`th of `n` ranges of `player_id` (a hash: the players spread evenly), in sort order, as a condition starting
/// with ` AND` (empty when `n` is 1). NULL goes with the last range, as it sorts last.
pub(super) fn player_range(k: i64, n: i64) -> String {
    let bound = |k: i64| (i64::MAX / n) * k;
    let mut range = vec![];
    if k > 0 {
        range.push(format!("player_id >= {}", bound(k)));
    }
    if k < n - 1 {
        range.push(format!("player_id < {}", bound(k + 1)));
    }
    if range.is_empty() {
        String::new()
    } else if k == n - 1 {
        format!(" AND ({} OR player_id IS NULL)", range.join(" AND "))
    } else {
        format!(" AND {}", range.join(" AND "))
    }
}

pub(super) fn player_chunks(rows: i64) -> i64 {
    ((rows + PLAYER_CHUNK_ROWS - 1) / PLAYER_CHUNK_ROWS).max(1)
}

/// Tables read one player at a time (`metric_values`, `metric_player`, `player_champion_metric`,
/// `player_champion_games`) are written as sorted runs, numbered in `_run`: a pass appends its rows sorted by player as
/// a new run, then the two newest runs are merged (their rows written again, sorted, as one new run) while the older
/// is less than `RUN_RATIO` times as large as the newer. The runs grow geometrically: a player's lookup reads one row
/// group per run (about ten at 1,000,000 games), and a row is written again a few times in its life, so a pass costs in
/// proportion to its rows. Sorting the whole table again every 12 passes cost 90 s at 1,000,000 games, whatever the
/// lot.
const RUN_RATIO: i64 = 4;

/// The tables of an earlier version get `_run` (one run): called before the pass, in a transaction of its own (adding
/// the column to 600 million rows in the transaction of the pass ran out of memory before it ended).
pub fn migrate_runs(conn: &Connection) -> Result<()> {
    for table in [
        "metric_values",
        "metric_player",
        "player_champion_metric",
        "player_champion_games",
    ] {
        if exists(conn, table) && !has_column(conn, table, "_run") {
            conn.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN _run BIGINT DEFAULT 1"
            ))?;
        }
    }
    Ok(())
}

/// The runs of one table, oldest first: `(run, rows written)`, kept in `_state_metrics` (`runs:<table>`).
pub(super) struct Runs {
    table: &'static str,
    order: &'static str,
    pub(super) list: Vec<(i64, i64)>,
}

impl Runs {
    pub(super) fn load(
        conn: &Connection,
        state: &BTreeMap<String, String>,
        table: &'static str,
        order: &'static str,
    ) -> Result<Self> {
        let mut runs = Runs {
            table,
            order,
            list: vec![],
        };
        if !exists(conn, table) {
            return Ok(runs);
        }
        if !has_column(conn, table, "_run") {
            migrate_runs(conn)?;
            runs.list = vec![(1, count(conn, table)?)];
            return Ok(runs);
        }
        let parsed: Option<Vec<(i64, i64)>> = state.get(&format!("runs:{table}")).map(|v| {
            v.split(',')
                .filter_map(|r| {
                    r.split_once(':')
                        .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
                })
                .collect()
        });
        runs.list = match parsed {
            Some(list) if !list.is_empty() => list,
            _ => {
                let mut stmt = conn.prepare(&format!(
                    "SELECT _run, count(*) FROM {table} GROUP BY _run ORDER BY _run"
                ))?;
                let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<Result<_, _>>()?
            }
        };
        Ok(runs)
    }

    fn next(&self) -> i64 {
        self.list.iter().map(|r| r.0).max().unwrap_or(0) + 1
    }

    /// The table was written in full, sorted, as run 1.
    pub(super) fn reset(&mut self, conn: &Connection) -> Result<()> {
        self.list = vec![(1, count(conn, self.table)?)];
        Ok(())
    }

    /// Appends the rows of `select` (the table's columns but `_run`) as a new run, a range of players at a time when
    /// they are many, then merges the newest runs.
    pub(super) fn append(&mut self, conn: &Connection, select: &str, rows_hint: i64) -> Result<()> {
        let (table, order, id) = (self.table, self.order, self.next());
        let n = player_chunks(rows_hint);
        let mut rows = 0;
        for k in 0..n {
            rows += conn.execute(
                &format!(
                    "INSERT INTO {table} BY NAME SELECT *, {id}::BIGINT AS _run FROM ({select}) WHERE true{} ORDER BY {order}",
                    player_range(k, n)
                ),
                [],
            )? as i64;
        }
        if rows > 0 {
            self.list.push((id, rows));
        }
        while let [.., (a, na), (b, nb)] = self.list[..] {
            if na >= RUN_RATIO * nb {
                break;
            }
            let id = self.next();
            let n = player_chunks(na + nb);
            let mut rows = 0;
            for k in 0..n {
                rows += conn.execute(
                    &format!(
                        "INSERT INTO {table} BY NAME SELECT * REPLACE ({id}::BIGINT AS _run) FROM {table}
                         WHERE _run IN ({a}, {b}){} ORDER BY {order}",
                        player_range(k, n)
                    ),
                    [],
                )? as i64;
            }
            conn.execute_batch(&format!("DELETE FROM {table} WHERE _run IN ({a}, {b})"))?;
            self.list.truncate(self.list.len() - 2);
            self.list.push((id, rows));
        }
        Ok(())
    }

    pub(super) fn state(&self) -> (String, String) {
        (
            format!("runs:{}", self.table),
            self.list
                .iter()
                .map(|(a, b)| format!("{a}:{b}"))
                .collect::<Vec<_>>()
                .join(","),
        )
    }
}
