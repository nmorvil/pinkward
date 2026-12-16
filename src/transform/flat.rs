//! Flat Parquet lots, their `riot_*` views, database setup and shared helpers.

use crate::{
    config::Config,
    flatten::{Def, DEFS},
    metrics,
};
use anyhow::{bail, Context, Result};
use duckdb::Connection;
use std::{collections::BTreeSet, path::Path};

fn sql_literal(name: &str, v: &toml::Value) -> Result<String> {
    Ok(match v {
        toml::Value::Integer(i) => i.to_string(),
        toml::Value::Float(f) => f.to_string(),
        toml::Value::Boolean(b) => b.to_string(),
        toml::Value::String(s) => crate::sql::lit(s),
        // A list (`lane_minutes = [5, 10, 15]`): a DuckDB list, for `list_contains(getvariable('x'), …)`.
        toml::Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(|v| match v {
                    toml::Value::Array(_) => bail!("param {name}: a list cannot hold lists"),
                    v => sql_literal(name, v),
                })
                .collect::<Result<Vec<_>>>()?
                .join(", ")
        ),
        _ => bail!("param {name}: only numbers, booleans, strings and lists of them are supported"),
    })
}

pub(super) fn setup(conn: &Connection, cfg: &Config) -> Result<()> {
    let tmp = cfg.storage.dir.join("tmp");
    std::fs::create_dir_all(&tmp)?;
    crate::keys::install(conn)?;
    conn.execute_batch(&format!(
        "SET preserve_insertion_order = false; SET checkpoint_threshold = '4GB'; SET parquet_metadata_cache = true; SET memory_limit = '{0}'; SET VARIABLE pw_memory_limit = '{0}'; SET temp_directory = {1};
         CREATE TABLE IF NOT EXISTS _state_models(model VARCHAR PRIMARY KEY, fingerprint VARCHAR);
         CREATE TABLE IF NOT EXISTS _state_lots(model VARCHAR, lot VARCHAR, PRIMARY KEY (model, lot));
         CREATE TABLE IF NOT EXISTS _state_fit(model VARCHAR PRIMARY KEY, input_rows BIGINT);
         ALTER TABLE _state_fit ADD COLUMN IF NOT EXISTS source_rows BIGINT;
         CREATE TABLE IF NOT EXISTS _state_gen(model VARCHAR PRIMARY KEY, gen BIGINT, ver BIGINT);",
        cfg.storage.memory_limit.replace('\'', ""),
        crate::sql::path(&tmp),
    ))?;
    // Before the flat Parquet lots, `riot_*` were tables of this database: they are views now.
    for d in DEFS {
        if table_exists(conn, d.name)? {
            conn.execute_batch(&format!("DROP TABLE {}", d.name))?;
        }
    }
    conn.execute_batch("DELETE FROM _state_lots WHERE model LIKE 'riot_%'")?;
    metrics::migrate_runs(conn)?;
    for (name, v) in &cfg.params {
        if !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            bail!("invalid param name {name:?}");
        }
        conn.execute_batch(&format!("SET VARIABLE {name} = {}", sql_literal(name, v)?))?;
    }
    Ok(())
}

/// Every flat lot on disk, as paths relative to the riot dir (`riot_frames/date=…/lot-….parquet`).
pub(crate) fn list_lots(riot: &Path) -> Vec<String> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.filter_map(|e| e.ok()) {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out);
            } else if p.extension().is_some_and(|x| x == "parquet") {
                if let Ok(rel) = p.strip_prefix(root) {
                    out.push(rel.to_string_lossy().into_owned());
                }
            }
        }
    }
    let mut out = vec![];
    walk(riot, riot, &mut out);
    out.sort();
    out
}

/// Rows of the lots of these flat tables, from the Parquet footers. A lot never changes once written (a prune rewrites
/// it: its size and time change), so the count of each file is kept in `_state_lot_rows`: every pass read every footer
/// again (40 s on 10,000 lots, in a process that had not read them yet).
pub(super) fn flat_rows(
    conn: &Connection,
    riot: &Path,
    lots: &[String],
    tables: &BTreeSet<usize>,
) -> Result<i64> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS _state_lot_rows(lot VARCHAR PRIMARY KEY, len BIGINT, mtime BIGINT, rows BIGINT)",
    )?;
    let mut known: std::collections::HashMap<String, (i64, i64, i64)> = Default::default();
    {
        let mut stmt = conn.prepare("SELECT lot, len, mtime, rows FROM _state_lot_rows")?;
        for row in stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?, r.get(3)?)))
        })? {
            let (lot, v) = row?;
            known.insert(lot, v);
        }
    }
    let mut n = 0;
    let mut fresh: Vec<(String, i64, i64, i64)> = vec![];
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for &t in tables {
        for l in table_lots(lots, DEFS[t].name) {
            seen.insert(l);
            let path = riot.join(l);
            let meta = std::fs::metadata(&path).with_context(|| format!("opening {l}"))?;
            let mtime = meta
                .modified()
                .ok()
                .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_micros() as i64);
            let len = meta.len() as i64;
            if let Some(&(l0, m0, rows)) = known.get(l.as_str()) {
                if (l0, m0) == (len, mtime) {
                    n += rows;
                    continue;
                }
            }
            let file = std::fs::File::open(&path).with_context(|| format!("opening {l}"))?;
            let reader = parquet::file::reader::SerializedFileReader::new(file)
                .with_context(|| format!("reading the footer of {l}"))?;
            let rows = parquet::file::reader::FileReader::metadata(&reader)
                .file_metadata()
                .num_rows();
            fresh.push((l.clone(), len, mtime, rows));
            n += rows;
        }
    }
    // Lots of these tables that are gone (merged, pruned to nothing).
    let gone: Vec<String> = known
        .keys()
        .filter(|k| {
            tables
                .iter()
                .any(|&t| k.starts_with(&format!("{}/", DEFS[t].name)))
                && !seen.contains(k.as_str())
        })
        .map(|k| crate::sql::lit(k))
        .collect();
    for chunk in gone.chunks(1000) {
        conn.execute_batch(&format!(
            "DELETE FROM _state_lot_rows WHERE lot IN ({})",
            chunk.join(", ")
        ))?;
    }
    if !fresh.is_empty() {
        let lots: Vec<String> = fresh.iter().map(|(l, ..)| crate::sql::lit(l)).collect();
        for chunk in lots.chunks(1000) {
            conn.execute_batch(&format!(
                "DELETE FROM _state_lot_rows WHERE lot IN ({})",
                chunk.join(", ")
            ))?;
        }
        let mut app = conn.appender("_state_lot_rows")?;
        for (l, len, mtime, rows) in &fresh {
            app.append_row(duckdb::params![l, len, mtime, rows])?;
        }
        app.flush()?;
    }
    Ok(n)
}

/// The lots of one flat table.
pub(crate) fn table_lots<'a>(lots: &'a [String], table: &str) -> impl Iterator<Item = &'a String> {
    let prefix = format!("{table}/");
    lots.iter().filter(move |l| l.starts_with(&prefix))
}

/// (Re)defines the view `riot_*` of one table over the given files. Lots written at different times may have
/// different columns: `union_by_name` fills the gaps with NULL, and the seed columns exist even before the first lot.
pub(super) fn riot_view(conn: &Connection, riot: &Path, d: &Def, files: &[&String]) -> Result<()> {
    let seed = seed_columns(d.seed);
    let sql = if files.is_empty() {
        format!(
            "CREATE OR REPLACE TEMP VIEW {} AS SELECT {seed} WHERE false",
            d.name
        )
    } else {
        let files = files
            .iter()
            .map(|l| crate::sql::path(&riot.join(l)))
            .collect::<Vec<_>>()
            .join(", ");
        let read = format!(
            "SELECT * FROM read_parquet([{files}], union_by_name = true, hive_partitioning = false)"
        );
        // The union with the seed columns costs every query that reads the view (10 ms on riot_participants and its
        // 300 columns): it is left out when the lots already have every seed column, with the seed's type.
        let mut stmt = conn.prepare(&format!("DESCRIBE {read}"))?;
        let have: BTreeSet<(String, String)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?.to_lowercase(),
                    r.get::<_, String>(1)?,
                ))
            })?
            .collect::<Result<_, _>>()?;
        let covered = d.seed.split(", ").all(|c| {
            c.rsplit_once(' ').is_some_and(|(n, ty)| {
                have.contains(&(n.trim_matches('"').to_lowercase(), ty.to_string()))
            })
        });
        if covered {
            format!("CREATE OR REPLACE TEMP VIEW {} AS {read}", d.name)
        } else {
            format!(
                "CREATE OR REPLACE TEMP VIEW {} AS SELECT * FROM (SELECT {seed} WHERE false) UNION ALL BY NAME {read}",
                d.name
            )
        }
    };
    conn.execute_batch(&sql)
        .with_context(|| format!("creating view {}", d.name))
}

/// Exposes each flat table as a view `riot_*` over the given lots.
pub(crate) fn riot_views(conn: &Connection, riot: &Path, lots: &[String]) -> Result<()> {
    for d in DEFS {
        let files: Vec<&String> = table_lots(lots, d.name).collect();
        riot_view(conn, riot, d, &files)?;
    }
    Ok(())
}

/// `a BIGINT, b VARCHAR` → `NULL::BIGINT AS a, NULL::VARCHAR AS b`
fn seed_columns(seed: &str) -> String {
    seed.split(", ")
        .map(|c| {
            let (name, ty) = c.rsplit_once(' ').expect("seed column: name TYPE");
            format!("NULL::{ty} AS {name}")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Does this flat table have a column of that name?
pub(super) fn has_column(d: &Def, col: &str) -> bool {
    d.seed.split(", ").any(|c| {
        c.rsplit_once(' ')
            .is_some_and(|(n, _)| n.trim_matches('"').eq_ignore_ascii_case(col))
    })
}

/// A model table of the main database (a temporary view of the same name does not count).
pub(crate) fn table_exists(conn: &Connection, name: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT count(*) FROM duckdb_tables() WHERE table_name = ? AND schema_name = 'main' AND NOT temporary AND database_name = current_database()",
        [name],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

/// Row count and order-independent hash of a table: tells whether a rebuild changed anything.
pub(super) fn content_hash(conn: &Connection, name: &str) -> Result<(i64, String)> {
    Ok(conn.query_row(
        &format!("SELECT count(*), coalesce(sum(hash(t)::HUGEINT), 0)::VARCHAR FROM {name} t"),
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}
