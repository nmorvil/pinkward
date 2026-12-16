//! Temporary views that show only the new rows of incremental tables, in arrival ranges.

use anyhow::Result;
use duckdb::Connection;

use super::stage::Stage;
use crate::sql::ident;

/// Games computed in one query when the match-grain metrics are computed from scratch.
const METRIC_CHUNK_GAMES: i64 = 100_000;

/// Ranges of arrival numbers (inclusive) of about `METRIC_CHUNK_GAMES` games each, in arrival order.
pub(super) fn arrival_ranges(conn: &Connection, st: &Stage) -> Result<Vec<(i64, i64)>> {
    let db = ident(&st.db_name);
    let mut stmt = conn.prepare(&format!(
        "SELECT _arrival, count(DISTINCT match_key) FROM {db}.main.stg_participants GROUP BY 1 ORDER BY 1"
    ))?;
    let lots = stmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out: Vec<(i64, i64)> = vec![];
    let mut games = 0;
    for (a, n) in lots {
        match out.last_mut() {
            Some(last) if games + n <= METRIC_CHUNK_GAMES => {
                last.1 = a;
                games += n;
            }
            _ => {
                out.push((a, a));
                games = n;
            }
        }
    }
    Ok(out)
}

/// Mask of an incremental table: only the rows of the new games, through the same name (a temporary view).
pub(super) struct Masks<'a> {
    pub(super) stage: &'a Stage<'a>,
    pub(super) names: Vec<String>,
}

impl Masks<'_> {
    /// Masks these tables. With arrival numbers, the arrival numbers of the new games in every table are read in one
    /// query.
    pub(super) fn set(&mut self, conn: &Connection, names: &[&str]) -> Result<()> {
        let db = ident(&self.stage.db_name);
        let by_key = "match_key IN (SELECT match_key FROM _metric_new)";
        // A game's rows carry, in every table keyed by game, the arrival number of the lot it came in: the numbers
        // of the new games are read once, from the table of games. Reading them from each table scanned the keys of
        // every one (440 million rows for `stg_items`): 1.4 s at 1,000,000 games.
        let mut arrivals: Vec<String> = vec![];
        if self.stage.arrival && !names.is_empty() {
            let mut stmt = conn.prepare(&format!(
                "SELECT DISTINCT _arrival FROM {db}.main.stg_participants WHERE {by_key}"
            ))?;
            for a in stmt.query_map([], |r| r.get::<_, i64>(0))? {
                arrivals.push(a?.to_string());
            }
        }
        for &name in names {
            let sql = if self.stage.arrival {
                // The rows that came with the same lots as the new games: a range of the table.
                match Some(&arrivals).filter(|l| !l.is_empty()) {
                    None => {
                        format!("SELECT * EXCLUDE (_arrival) FROM {db}.main.{name} WHERE false")
                    }
                    Some(list) if list.len() > 1000 => {
                        format!("SELECT * EXCLUDE (_arrival) FROM {db}.main.{name} WHERE {by_key}")
                    }
                    Some(list) => format!(
                        "SELECT * EXCLUDE (_arrival) FROM {db}.main.{name} WHERE _arrival IN ({})",
                        list.join(", ")
                    ),
                }
            } else {
                format!("SELECT * FROM {db}.main.{name} WHERE {by_key}")
            };
            conn.execute_batch(&format!("CREATE OR REPLACE TEMP VIEW {name} AS {sql}"))?;
            self.names.push(name.to_string());
        }
        Ok(())
    }

    /// Back to what the transform engine leaves: the table, without its `_arrival` column.
    pub(super) fn clear(&mut self, conn: &Connection) {
        let db = ident(&self.stage.db_name);
        for name in self.names.drain(..) {
            let _ = conn.execute_batch(&format!("DROP VIEW IF EXISTS temp.main.{name}"));
            if self.stage.arrival {
                let _ = conn.execute_batch(&format!(
                    "CREATE OR REPLACE TEMP VIEW {name} AS SELECT * EXCLUDE (_arrival) FROM {db}.main.{name}"
                ));
            }
        }
    }
}
