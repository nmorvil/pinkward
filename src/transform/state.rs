//! Pass state: the model book (`_state_*`), the current `riot_*` views and the keys of new lots.

use super::flat::{hash_of, riot_view, table_exists, table_lots};
use crate::{flatten::DEFS, keys};
use anyhow::Result;
use duckdb::Connection;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// The keys of some lots: the filter on them (`IN (...)`) and their arrival numbers.
#[derive(Debug, Clone)]
pub(super) struct KeySet {
    pub(super) filter: String,
    pub(super) arrivals: Vec<i64>,
}

/// The state of the models (`_state_models`, `_state_lots`, `_state_gen`), read once when a pass starts and written
/// once when its models are done: the pass is one transaction, and a few statements per model on these tables were a
/// tenth of a pass on a hundred games.
#[derive(Default)]
pub(super) struct Book {
    fingerprints: BTreeMap<String, String>,
    pub(super) lots: BTreeMap<String, BTreeSet<String>>,
    /// To write: the fingerprints that changed, the models whose lots start again (rebuilt), the lots computed, the
    /// generations to move.
    dirty: BTreeSet<String>,
    reset: BTreeSet<String>,
    computed: Vec<(String, String)>,
    generations: Vec<(String, bool)>,
}

impl Book {
    pub(super) fn read(conn: &Connection) -> Result<Self> {
        let mut book = Book::default();
        let mut stmt = conn.prepare("SELECT model, fingerprint FROM _state_models")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (model, fp) = row?;
            book.fingerprints.insert(model, fp);
        }
        let mut stmt = conn.prepare("SELECT model, lot FROM _state_lots")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (model, lot) = row?;
            book.lots.entry(model).or_default().insert(lot);
        }
        Ok(book)
    }

    pub(super) fn matches(&self, model: &str, fp: &str) -> bool {
        self.fingerprints.get(model).is_some_and(|f| f == fp)
    }

    /// The model's table is what this fingerprint gives.
    pub(super) fn fingerprint(&mut self, model: &str, fp: &str) {
        self.fingerprints.insert(model.to_string(), fp.to_string());
        self.dirty.insert(model.to_string());
    }

    /// The model was computed with this fingerprint: rebuilt from scratch (`full`) or extended with `lots`.
    pub(super) fn computed(&mut self, model: &str, fp: &str, full: bool, lots: &[&String]) {
        self.fingerprint(model, fp);
        if full {
            self.reset.insert(model.to_string());
            self.computed.retain(|(m, _)| m != model);
        }
        self.computed
            .extend(lots.iter().map(|l| (model.to_string(), l.to_string())));
        self.generations.push((model.to_string(), full));
    }

    pub(super) fn write(&mut self, conn: &Connection) -> Result<()> {
        let list = |names: &mut dyn Iterator<Item = &String>| {
            names
                .map(|n| format!("'{}'", n.replace('\'', "''")))
                .collect::<Vec<_>>()
                .join(", ")
        };
        if !self.reset.is_empty() {
            conn.execute_batch(&format!(
                "DELETE FROM _state_lots WHERE model IN ({})",
                list(&mut self.reset.iter())
            ))?;
        }
        let mut app = conn.appender("_state_lots")?;
        app.append_rows(self.computed.iter().map(|(m, l)| [m.as_str(), l.as_str()]))?;
        app.flush()?;
        if !self.dirty.is_empty() {
            let fps: Vec<String> = self
                .dirty
                .iter()
                .map(|m| {
                    format!(
                        "('{}', '{}')",
                        m.replace('\'', "''"),
                        self.fingerprints[m].replace('\'', "''")
                    )
                })
                .collect();
            conn.execute_batch(&format!(
                "INSERT OR REPLACE INTO _state_models VALUES {}",
                fps.join(", ")
            ))?;
        }
        if !self.generations.is_empty() {
            // What the metrics stage reads: when a table was rebuilt (generation) or extended (version).
            let gens: Vec<String> = self
                .generations
                .iter()
                .map(|(m, full)| format!("('{}', {}, 1)", m.replace('\'', "''"), *full as i64))
                .collect();
            conn.execute_batch(&format!(
                "INSERT INTO _state_gen VALUES {} ON CONFLICT (model) DO UPDATE SET gen = _state_gen.gen + excluded.gen, ver = _state_gen.ver + 1",
                gens.join(", ")
            ))?;
        }
        self.dirty.clear();
        self.reset.clear();
        self.computed.clear();
        self.generations.clear();
        Ok(())
    }

    /// A model that became a view.
    pub(super) fn forget(&mut self, model: &str) {
        self.fingerprints.remove(model);
        self.lots.remove(model);
    }
}

/// How a `riot_*` view is currently defined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RiotMode {
    /// Seed columns, no rows: enough to create a view over it.
    Empty,
    Full,
    /// Only some lots, identified by a hash of their list.
    Subset(u64),
}

/// State of a pass that lives across models.
pub(super) struct State {
    /// Name of the main database, to name a table that a temporary view of the same name hides.
    pub(super) db_name: String,
    pub(super) riot: Vec<Option<RiotMode>>,
    /// Models whose table changed during the pass, and those rebuilt from scratch with a different result.
    pub(super) changed: BTreeSet<usize>,
    pub(super) rebuilt: BTreeSet<usize>,
    /// Temporary objects hiding upstream tables while an incremental model runs (and whether the table carries
    /// `_arrival`, to hide again once unmasked).
    pub(super) masks: Vec<(String, bool)>,
    /// Keys of the new lots, by key column: each lot is read once per pass (`_lot_<col>`), and the models that read
    /// the same lots share `_keys_<col>` and `_arr_<col>`.
    pub(super) lots_read: BTreeMap<String, BTreeSet<String>>,
    pub(super) key_sets: BTreeMap<String, (u64, KeySet)>,
    pub(super) first_seen: BTreeMap<(String, u64), bool>,
    /// Columns of the model tables, read when a mask needs them.
    pub(super) columns: BTreeMap<String, BTreeSet<String>>,
    pub(super) book: Book,
    /// Trial: incremental tables carry `_arrival` (`storage.arrival`).
    pub(super) arrival: bool,
}

impl State {
    pub(super) fn set_riot(
        &mut self,
        conn: &Connection,
        riot: &Path,
        lots: &[String],
        table: usize,
        mode: RiotMode,
        files: &[&String],
    ) -> Result<()> {
        if self.riot[table] == Some(mode) {
            return Ok(());
        }
        let d = &DEFS[table];
        match mode {
            RiotMode::Empty => riot_view(conn, riot, d, &[])?,
            RiotMode::Full => {
                riot_view(conn, riot, d, &table_lots(lots, d.name).collect::<Vec<_>>())?
            }
            RiotMode::Subset(_) => {
                let own: Vec<&String> = files
                    .iter()
                    .copied()
                    .filter(|l| l.starts_with(&format!("{}/", d.name)))
                    .collect();
                riot_view(conn, riot, d, &own)?
            }
        }
        self.riot[table] = Some(mode);
        Ok(())
    }

    /// The incremental tables hold `_arrival`; the SQL of the models reads them through a view without it.
    pub(super) fn hide_arrival(&self, conn: &Connection, name: &str) {
        let db = self.db_name.replace('"', "\"\"");
        let _ = conn.execute_batch(&format!(
            "CREATE OR REPLACE TEMP VIEW {name} AS SELECT * EXCLUDE (_arrival) FROM \"{db}\".main.{name}"
        ));
    }

    pub(super) fn drop_masks(&mut self, conn: &Connection) {
        for (m, arrival) in std::mem::take(&mut self.masks) {
            let _ = conn.execute_batch(&format!("DROP VIEW IF EXISTS temp.main.{m}"));
            if arrival {
                self.hide_arrival(conn, &m);
            }
        }
    }

    /// The keys of `col` found in these lots (a derived key, `match_key`, is computed on the distinct values of its
    /// flat column only), in `_keys_<col>`, with their arrival numbers in `_arr_<col>` (the timestamp of the lot each
    /// came in).
    pub(super) fn keys_of(
        &mut self,
        conn: &Connection,
        riot: &Path,
        col: &str,
        typed: &str,
        files: &[&String],
    ) -> Result<KeySet> {
        let id = hash_of(files);
        if let Some((done, ks)) = self.key_sets.get(col) {
            if *done == id {
                return Ok(ks.clone());
            }
        }
        let read = self.lots_read.entry(col.to_string()).or_default();
        let new: Vec<&String> = files
            .iter()
            .copied()
            .filter(|l| !read.contains(*l))
            .collect();
        let table = format!("_lot_{col}");
        if read.is_empty() {
            // Typed like the key: the flat column comes from a view that has it.
            conn.execute_batch(&format!(
                "CREATE OR REPLACE TEMP TABLE {table} AS SELECT NULL::VARCHAR AS lot, {} AS k, NULL::BIGINT AS a FROM {typed} WHERE false",
                keys::derive(col, &format!("\"{}\"", keys::source(col)))
            ))?;
        }
        if !new.is_empty() {
            conn.execute_batch(&format!(
                "INSERT INTO {table} {}",
                lot_keys_query(riot, col, &new)
            ))?;
            read.extend(new.iter().map(|l| l.to_string()));
        }
        let lots = if files.is_empty() {
            "NULL".to_string()
        } else {
            files
                .iter()
                .map(|l| format!("'{}'", l.replace('\'', "''")))
                .collect::<Vec<_>>()
                .join(", ")
        };
        conn.execute_batch(&format!(
            "CREATE OR REPLACE TEMP TABLE _keys_{col} AS SELECT DISTINCT k AS \"{col}\" FROM {table} WHERE lot IN ({lots});
             CREATE OR REPLACE TEMP TABLE _arr_{col} AS SELECT k, min(a) AS a FROM {table} WHERE lot IN ({lots}) GROUP BY k;"
        ))?;
        let mut stmt = conn.prepare(&format!("SELECT DISTINCT a FROM _arr_{col}"))?;
        let arrivals = stmt
            .query_map([], |r| r.get::<_, i64>(0))?
            .collect::<Result<_, _>>()?;
        let ks = KeySet {
            filter: key_filter(conn, col)?,
            arrivals,
        };
        self.key_sets.insert(col.to_string(), (id, ks.clone()));
        Ok(ks)
    }

    /// Has the table `name` of the main database a column `col`? (A table rebuilt during the pass keeps its columns
    /// unless its SQL changed, which rebuilds what reads it.)
    pub(super) fn has_column(&mut self, conn: &Connection, name: &str, col: &str) -> Result<bool> {
        if !self.columns.contains_key(name) {
            let mut stmt = conn.prepare(
                "SELECT lower(column_name) FROM duckdb_columns() WHERE table_name = ? AND schema_name = 'main' AND database_name = ?",
            )?;
            let cols = stmt
                .query_map([name, self.db_name.as_str()], |r| r.get::<_, String>(0))?
                .collect::<Result<_, _>>()?;
            self.columns.insert(name.to_string(), cols);
        }
        Ok(self.columns[name].contains(&col.to_lowercase()))
    }

    /// At the end of a pass: the key tables.
    pub(super) fn drop_keys(&mut self, conn: &Connection) {
        for col in std::mem::take(&mut self.lots_read).into_keys() {
            let _ = conn.execute_batch(&format!(
                "DROP TABLE IF EXISTS temp.main._lot_{col}; DROP TABLE IF EXISTS temp.main._keys_{col}; DROP TABLE IF EXISTS temp.main._arr_{col};"
            ));
        }
        self.key_sets.clear();
        self.first_seen.clear();
    }
}

/// `(lot, k, a)` rows: the lot (relative to the riot dir), a value of a key column and the arrival number of the lot,
/// the timestamp in the file name (`lot-20261214T005047157.parquet`). A derived key is computed once per value of its
/// flat column.
///
/// A game's rows all come in one lot, and a lot writes every match table under the same name: the games of a lot of
/// any of them are read from its twin in `riot_matches` (one row per game) when there is one. Reading them from the
/// lot itself scanned 2.5 billion rows of `riot_kill_damage` (86 s) and 1.2 billion of `riot_events` (45 s) at
/// 1,000,000 games.
fn lot_keys_query(riot: &Path, col: &str, files: &[&String]) -> String {
    let prefix = riot.join("x").display().to_string().chars().count();
    let src = keys::source(col);
    let twin = |l: &str| -> Option<(String, String)> {
        let (table, rest) = l.split_once('/')?;
        let twin = format!("riot_matches/{rest}");
        (src == "match_id" && table != "riot_matches" && riot.join(&twin).is_file())
            .then(|| (table.to_string(), twin))
    };
    // Files read for the keys of lots of one table, by the table they stand for (None: themselves).
    let mut groups: BTreeMap<Option<String>, Vec<String>> = BTreeMap::new();
    for l in files {
        match twin(l) {
            Some((table, path)) => groups.entry(Some(table)).or_default().push(path),
            None => groups.entry(None).or_default().push(l.to_string()),
        }
    }
    let parts: Vec<String> = groups
        .iter()
        .map(|(table, paths)| {
            let list = paths
                .iter()
                .map(|l| format!("'{}'", riot.join(l).display().to_string().replace('\'', "''")))
                .collect::<Vec<_>>()
                .join(", ");
            let lot = match table {
                Some(t) => format!("'{t}' || substr(filename, {})", prefix + "riot_matches".len()),
                None => format!("substr(filename, {prefix})"),
            };
            format!(
                "SELECT {lot} AS lot, \"{src}\" AS v,
                     min(coalesce(TRY_CAST(replace(regexp_extract(filename, 'lot-([0-9T]+)', 1), 'T', '') AS BIGINT), 0)) AS a
                 FROM read_parquet([{list}], union_by_name = true, hive_partitioning = false, filename = true) GROUP BY ALL"
            )
        })
        .collect();
    format!(
        "SELECT lot, {} AS k, a FROM ({})",
        keys::derive(col, "v"),
        parts.join("\nUNION ALL\n")
    )
}

/// A match is never collected twice, so the keys of the lots being read are new, and there is nothing to delete,
/// when `_state_matches` says these lots are where each of them was first collected. Anything else (another key,
/// no such table, a merged lot) keeps the delete.
pub(super) fn keys_first_seen(conn: &Connection, key: &str, todo: &[&String]) -> Result<bool> {
    if keys::source(key) != "match_id" || !table_exists(conn, "_state_matches")? {
        return Ok(false);
    }
    let names: Vec<String> = todo
        .iter()
        .map(|l| l.rsplit('/').next().unwrap_or(l))
        .map(|n| format!("'{}'", n.replace('\'', "''")))
        .collect();
    if names.is_empty() || names.iter().any(|n| n.contains('+')) {
        return Ok(false);
    }
    // The rows of these lots are read first: deriving the key of every collected match cost 0.4 s per set of lots
    // at 1,000,000 games.
    let others: i64 = conn.query_row(
        &format!(
            "SELECT count(*) FROM _keys_{key} k
             WHERE k.\"{key}\" IS NULL OR k.\"{key}\" NOT IN (SELECT {} FROM _state_matches WHERE lot IN ({}))",
            keys::derive(key, "match_id"),
            names.join(", ")
        ),
        [],
        |r| r.get(0),
    )?;
    Ok(others == 0)
}

/// `IN (...)` over the keys of the new lots (table `_keys_<col>`). A short list of literals becomes a filter on the
/// scan of the big tables (it prunes whole row groups); a long one stays a subquery.
fn key_filter(conn: &Connection, col: &str) -> Result<String> {
    let n: i64 = conn.query_row(&format!("SELECT count(*) FROM _keys_{col}"), [], |r| {
        r.get(0)
    })?;
    if n > 20_000 {
        return Ok(format!("IN (SELECT \"{col}\" FROM _keys_{col})"));
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT \"{col}\"::VARCHAR FROM _keys_{col} WHERE \"{col}\" IS NOT NULL"
    ))?;
    let quoted = !keys::is_integer(col);
    let keys: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .map(|k| {
            k.map(|k| {
                if quoted {
                    format!("'{}'", k.replace('\'', "''"))
                } else {
                    k
                }
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(if keys.is_empty() {
        "IN (SELECT NULL WHERE false)".to_string()
    } else {
        format!("IN ({})", keys.join(", "))
    })
}

/// The mode of a flat table whose view shows the new lots: tables without any new lot show nothing.
pub(super) fn mode_for(mode: RiotMode, todo: &[&String], t: usize) -> RiotMode {
    let prefix = format!("{}/", DEFS[t].name);
    let mine: Vec<&&String> = todo.iter().filter(|l| l.starts_with(&prefix)).collect();
    match mode {
        RiotMode::Subset(_) => RiotMode::Subset(hash_of(&mine)),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deletes_are_skipped_only_for_keys_first_collected_in_these_lots() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE _state_matches(match_id VARCHAR PRIMARY KEY, collected_at TIMESTAMP, lot VARCHAR);
             INSERT INTO _state_matches VALUES ('a', now(), 'lot-2.parquet'), ('b', now(), 'lot-1.parquet');
             CREATE TEMP TABLE _keys_match_id AS SELECT 'a' AS match_id;",
        )
        .unwrap();
        let (l1, l2, merged) = (
            "riot_matches/date=x/lot-1.parquet".to_string(),
            "riot_matches/date=x/lot-2.parquet".to_string(),
            "riot_matches/date=x/lot-1+2.parquet".to_string(),
        );
        assert!(keys_first_seen(&conn, "match_id", &[&l2]).unwrap());
        assert!(!keys_first_seen(&conn, "match_id", &[&l1]).unwrap());
        assert!(!keys_first_seen(&conn, "match_id", &[&merged]).unwrap());
        assert!(!keys_first_seen(&conn, "other", &[&l2]).unwrap());
        conn.execute_batch(
            "CREATE OR REPLACE TEMP TABLE _keys_match_id AS SELECT 'zzz' AS match_id",
        )
        .unwrap();
        assert!(!keys_first_seen(&conn, "match_id", &[&l2]).unwrap());
    }
}
