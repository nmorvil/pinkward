//! The `_state_metrics` key-value state, the model versions it reads and the signatures that say
//! whether a metric must be computed again.

use anyhow::Result;
use duckdb::{params, Connection};
use std::collections::BTreeMap;

use super::model::{computed_sql, Grain, Metric};
use super::sql::lit;
use super::stage::Deps;

pub(super) fn hash_of<T: std::hash::Hash>(v: T) -> String {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// Key-value state of the stage (`_state_metrics`): what each metric was last computed from.
pub(crate) fn state_table(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS _state_metrics(key VARCHAR PRIMARY KEY, value VARCHAR)",
    )?;
    Ok(())
}

pub(crate) fn state_read(conn: &Connection) -> BTreeMap<String, String> {
    // A failed query would abort the transaction it runs in: the table is looked for first.
    if !exists(conn, "_state_metrics") {
        return BTreeMap::new();
    }
    let read = || -> Result<BTreeMap<String, String>> {
        let mut stmt = conn.prepare("SELECT key, value FROM _state_metrics")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    };
    read().unwrap_or_default()
}

/// Writes several keys in one statement.
pub(crate) fn state_write_all(conn: &Connection, kv: &[(String, String)]) -> Result<()> {
    if kv.is_empty() {
        return Ok(());
    }
    let values: Vec<String> = kv
        .iter()
        .map(|(k, v)| format!("('{}', '{}')", lit(k), lit(v)))
        .collect();
    conn.execute_batch(&format!(
        "INSERT OR REPLACE INTO _state_metrics VALUES {}",
        values.join(", ")
    ))?;
    Ok(())
}

pub(crate) fn state_write(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO _state_metrics VALUES (?, ?)",
        params![key, value],
    )?;
    Ok(())
}

/// `(generation, version)` of every model: the generation moves when its table was rebuilt, the version at every
/// change (a rebuild or new rows). Written by the transform engine (`_state_gen`).
pub(super) fn model_versions(conn: &Connection) -> BTreeMap<String, (i64, i64)> {
    let read = || -> Result<BTreeMap<String, (i64, i64)>> {
        let mut stmt = conn.prepare("SELECT model, gen, ver FROM _state_gen")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?))))?;
        Ok(rows.collect::<Result<_, _>>()?)
    };
    read().unwrap_or_default()
}

pub(super) fn exists(conn: &Connection, name: &str) -> bool {
    crate::transform::table_exists(conn, name).unwrap_or(false)
}

/// A table of the main database with that column.
pub(super) fn has_column(conn: &Connection, table: &str, col: &str) -> bool {
    exists(conn, table)
        && conn
            .query_row(
                "SELECT count(*) FROM duckdb_columns() WHERE table_name = ? AND column_name = ? AND schema_name = 'main' AND database_name = current_database()",
                [table, col],
                |r| r.get::<_, i64>(0),
            )
            .is_ok_and(|n| n > 0)
}

/// What a metric is computed from: its SQL, the views and tables it reads and the params. It follows the generation
/// (rebuilds) of the tables whose new rows it can compute alone: a match-grain metric those keyed by game, a
/// player-grain one those keyed by player. Any change of another incremental table (its version) changes it.
pub(super) fn metric_sig(
    m: &Metric,
    d: &Deps,
    params: &str,
    versions: &BTreeMap<String, (i64, i64)>,
) -> String {
    let get = |t: &String| versions.get(t).copied().unwrap_or((0, 0));
    let tables: Vec<(&String, i64)> = d
        .incremental
        .iter()
        .map(|(t, k)| (t, if follows(m, k) { get(t).0 } else { get(t).1 }))
        .chain(d.complete.iter().map(|t| (t, get(t).0)))
        .collect();
    hash_of((computed_sql(&m.sql), &d.views, params, tables))
}

/// Can the metric compute the new rows of an incremental table keyed by `key` on its own: a match-grain metric
/// those of new games, a player-grain metric those of the players a model keyed by player computed again.
fn follows(m: &Metric, key: &str) -> bool {
    match m.grain {
        Grain::Match => key == "match_key",
        Grain::Player => key == "player_id",
    }
}
