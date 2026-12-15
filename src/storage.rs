//! Storage of the flat tables: compaction of the Parquet lots.

use crate::{
    config::Config,
    db::Db,
    flatten::DEFS,
    transform::{list_lots, table_lots},
};
use anyhow::{bail, Context, Result};
use duckdb::Connection;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// `riot_frames/date=2026-12-13/lot-20261213T101010123.parquet` → (`date=2026-12-13`, `20261213T101010123`).
/// A compacted file is `lot-<first>+<last>.parquet`: `last` is `Some`.
struct LotName<'a> {
    day: &'a str,
    first: &'a str,
    last: Option<&'a str>,
}

fn parse(lot: &str) -> Option<LotName<'_>> {
    let mut parts = lot.split('/');
    let _table = parts.next()?;
    let day = parts.next()?;
    let stem = parts
        .next()?
        .strip_prefix("lot-")?
        .strip_suffix(".parquet")?;
    Some(match stem.split_once('+') {
        Some((first, last)) => LotName {
            day,
            first,
            last: Some(last),
        },
        None => LotName {
            day,
            first: stem,
            last: None,
        },
    })
}

fn quote(p: &Path) -> String {
    format!("'{}'", p.display().to_string().replace('\'', "''"))
}

/// What `run` and `collect --watch` call after a pass. A lab that only collects is compacted too: the first transform
/// rebuilds every model in chunks of about a thousand lots (a merged file weighs its lots), and reading 10,000 small
/// files instead of 200 cost that pass a fifth of its time (binding the views, opening each file).
pub fn compact_computed(cfg: &Config, db: &Db) -> Result<()> {
    compact(cfg, db, cfg.storage.compact_lots)
}

/// Merges runs of `per_file` consecutive lots of each flat table into one file (`lot-<first>+<last>.parquet`), same
/// columns, the rows in the table's `cluster` order. Only lots every incremental model has already computed are merged, so the state of the models stays
/// valid: a merged file is recorded as computed for the models that had computed all its lots.
///
/// Order of operations (a crash at any point is repaired by the next call): the merged file is written aside and
/// renamed, the state is moved to it in one transaction, the original lots are deleted. A merged file whose
/// originals are still there is finished first.
///
/// Stop the collection first: it holds the database.
pub fn compact(cfg: &Config, db: &Db, per_file: usize) -> Result<()> {
    if per_file < 2 {
        bail!("--lots-per-file must be at least 2");
    }
    let riot = cfg.riot_dir();
    db.with(|conn| {
        conn.execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS _state_lots(model VARCHAR, lot VARCHAR, PRIMARY KEY (model, lot));
             SET memory_limit = '{}';",
            cfg.storage.memory_limit.replace('\'', "")
        ))?;
        let mut merged = 0;
        for d in DEFS {
            let lots = list_lots(&riot);
            let mine: Vec<&String> = table_lots(&lots, d.name).collect();
            // 1. Merged files whose originals are still there (interrupted run): finish them.
            let spans: Vec<(&String, &str, &str)> = mine
                .iter()
                .filter_map(|l| parse(l).and_then(|n| n.last.map(|last| (*l, n.first, last))))
                .collect();
            for (file, first, last) in spans {
                let originals: Vec<&String> = mine
                    .iter()
                    .copied()
                    .filter(|l| {
                        parse(l).is_some_and(|n| n.last.is_none() && n.first >= first && n.first <= last)
                    })
                    .collect();
                if !originals.is_empty() {
                    swap_state(conn, file, &originals)?;
                    remove(&riot, &originals)?;
                }
            }
            // 2. Runs of plain lots.
            let lots = list_lots(&riot);
            let plain: Vec<&String> = table_lots(&lots, d.name)
                .filter(|l| parse(l).is_some_and(|n| n.last.is_none()))
                .collect();
            for run in plain.chunks(per_file).filter(|c| c.len() == per_file) {
                if !state_allows(conn, run)? {
                    continue;
                }
                let first = parse(run[0]).context("lot name")?;
                let last = parse(run[run.len() - 1]).context("lot name")?;
                let name = format!(
                    "{}/{}/lot-{}+{}.parquet",
                    d.name, first.day, first.first, last.first
                );
                let target = riot.join(&name);
                let tmp = target.with_extension("parquet.tmp");
                let files = run
                    .iter()
                    .map(|l| quote(&riot.join(l)))
                    .collect::<Vec<_>>()
                    .join(", ");
                let order = if d.cluster.is_empty() {
                    String::new()
                } else {
                    format!(" ORDER BY {}", d.cluster)
                };
                conn.execute_batch(&format!(
                    "COPY (SELECT * FROM read_parquet([{files}], union_by_name = true, hive_partitioning = false){order})
                     TO {} (FORMAT parquet, COMPRESSION zstd, ROW_GROUP_SIZE 122880)",
                    quote(&tmp)
                ))
                .with_context(|| format!("merging {} lots of {}", run.len(), d.name))?;
                std::fs::rename(&tmp, &target)?;
                let originals: Vec<&String> = run.to_vec();
                let name = name.to_string();
                swap_state(conn, &name, &originals)?;
                remove(&riot, &originals)?;
                merged += 1;
                println!("  {}: {} lots → {name}", d.name, run.len());
            }
        }
        if merged > 0 {
            println!("compacted {merged} runs");
        }
        Ok(())
    })
}

/// Every model that has computed some lot of the table has computed all of them (a model that has not computed
/// any would read the whole merged file in one go, and one that has computed only some would lose the others).
fn state_allows(conn: &Connection, run: &[&String]) -> Result<bool> {
    let mut stmt = conn.prepare("SELECT model, lot FROM _state_lots")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let want: BTreeSet<&str> = run.iter().map(|l| l.as_str()).collect();
    let table = run[0].split('/').next().unwrap_or_default();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for row in rows {
        let (model, lot) = row?;
        if lot.split('/').next() == Some(table) {
            let n = counts.entry(model).or_default();
            if want.contains(lot.as_str()) {
                *n += 1;
            }
        }
    }
    Ok(counts.values().all(|&n| n == run.len()))
}

/// The models that had computed all the originals have computed the merged file.
fn swap_state(conn: &Connection, merged: &str, originals: &[&String]) -> Result<()> {
    let want: BTreeSet<&str> = originals.iter().map(|l| l.as_str()).collect();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    {
        let mut stmt = conn.prepare("SELECT model, lot FROM _state_lots WHERE lot LIKE ?")?;
        let table = originals[0].split('/').next().unwrap_or_default();
        let rows = stmt.query_map([format!("{table}/%")], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (model, lot) = row?;
            if want.contains(lot.as_str()) {
                *counts.entry(model).or_default() += 1;
            }
        }
    }
    if let Some((model, n)) = counts.iter().find(|(_, &n)| n != originals.len()) {
        bail!(
            "{model} has computed {n} of the {} lots merged into {merged}",
            originals.len()
        );
    }
    conn.execute_batch("BEGIN")?;
    let res = (|| -> Result<()> {
        for model in counts.keys() {
            conn.execute(
                "INSERT OR IGNORE INTO _state_lots VALUES (?, ?)",
                [model.as_str(), merged],
            )?;
        }
        for o in originals {
            conn.execute("DELETE FROM _state_lots WHERE lot = ?", [o.as_str()])?;
        }
        Ok(())
    })();
    conn.execute_batch(if res.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
    res
}

fn remove(riot: &Path, originals: &[&String]) -> Result<()> {
    for o in originals {
        std::fs::remove_file(riot.join(o))?;
    }
    Ok(())
}
