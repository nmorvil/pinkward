//! Running one model: skip, rebuild, append, masks and arrival chunks.

use super::{
    flat::{content_hash, flat_rows, has_column, table_exists, table_lots},
    mark,
    model::Model,
    plan::{ModelPlan, Outcome, Plan},
    state::{keys_first_seen, mode_for, RiotMode, State},
};
use crate::{
    config::Config,
    flatten::DEFS,
    hash::hash_of,
    keys,
    sql::{ident, lit},
};
use anyhow::{bail, Result};
use duckdb::Connection;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::{Duration, Instant},
};

/// The keys a model keyed by player computed again, until the metrics stage has read them (`_state_moved_<key>`):
/// its player-grain metrics are computed again for those players only. A rebuild forgets them (the metrics are then
/// computed again in full).
fn moved(conn: &Connection, model: &str, key: &str, appended: bool) -> Result<()> {
    let table = format!("_state_moved_{key}");
    let exists = table_exists(conn, &table)?;
    if !appended {
        if exists {
            conn.execute(&format!("DELETE FROM {table} WHERE model = ?"), [model])?;
        }
        return Ok(());
    }
    if !exists {
        conn.execute_batch(&format!(
            "CREATE TABLE {table} AS SELECT NULL::VARCHAR AS model, \"{key}\" FROM _keys_{key} WHERE false"
        ))?;
    }
    conn.execute(
        &format!("INSERT INTO {table} SELECT DISTINCT ?, \"{key}\" FROM _keys_{key}"),
        [model],
    )?;
    Ok(())
}

/// The plan and pass-wide arguments a step works with, besides the state and connection.
struct Ctx<'a, 'b> {
    p: &'a Plan<'b>,
    i: usize,
    cfg: &'a Config,
    riot: &'a Path,
    lots: &'a [String],
}

impl Ctx<'_, '_> {
    fn model(&self) -> &Model {
        &self.p.models[self.i]
    }

    fn planned(&self) -> &ModelPlan {
        &self.p.of[self.i]
    }
}

pub(super) fn step(
    st: &mut State,
    conn: &Connection,
    p: &Plan,
    i: usize,
    cfg: &Config,
    riot: &Path,
    lots: &[String],
) -> Result<Outcome> {
    let ctx = Ctx {
        p,
        i,
        cfg,
        riot,
        lots,
    };
    let m = ctx.model();
    let mp = ctx.planned();
    // A temporary view left by an earlier pass (a model that was a view) would hide the table.
    let _ = conn.execute_batch(&format!("DROP VIEW IF EXISTS temp.main.{}", m.name));
    if mp.view {
        return run_view(st, conn, &ctx);
    }
    let fp = p.fingerprint(i, cfg);
    let exists = table_exists(conn, &m.name)?;
    let up_changed = mp.feeds.iter().any(|d| st.changed.contains(d));
    let up_rebuilt = mp.feeds.iter().any(|d| st.rebuilt.contains(d));
    let Some(key) = mp.key.as_deref() else {
        return run_complete(st, conn, &ctx, fp, exists, up_changed, up_rebuilt);
    };
    run_incremental(st, conn, &ctx, key, fp, exists, up_rebuilt)
}

/// A view model: binds its flat tables and creates the temporary view over its SQL.
fn run_view(st: &mut State, conn: &Connection, ctx: &Ctx) -> Result<Outcome> {
    let m = ctx.model();
    let mp = ctx.planned();
    // Binding the view needs its flat tables to exist, not to hold the lots.
    for &t in &mp.riot_sources {
        if st.riot[t].is_none() {
            st.set_riot(conn, ctx.riot, ctx.lots, t, RiotMode::Empty, &[])?;
        }
    }
    if table_exists(conn, &m.name)? {
        conn.execute_batch(&format!("DROP TABLE {}", m.name))?;
        conn.execute("DELETE FROM _state_models WHERE model = ?", [&m.name])?;
        conn.execute("DELETE FROM _state_lots WHERE model = ?", [&m.name])?;
        st.book.forget(&m.name);
    }
    conn.execute_batch(&format!(
        "CREATE OR REPLACE TEMP VIEW {} AS\n{}",
        m.name, mp.sql
    ))?;
    Ok(Outcome::View)
}

/// A complete model: rebuilt from every lot (or fitted), not incremental.
fn run_complete(
    st: &mut State,
    conn: &Connection,
    ctx: &Ctx,
    fp: String,
    exists: bool,
    up_changed: bool,
    up_rebuilt: bool,
) -> Result<Outcome> {
    let m = ctx.model();
    let mp = ctx.planned();
    let sql = mp.sql.as_str();
    // Rebuilt only when its SQL, the params, the lots it reads or an upstream table changed.
    let mine: Vec<&String> = mp
        .riot_sources
        .iter()
        .flat_map(|&t| table_lots(ctx.lots, DEFS[t].name))
        .collect();
    let fit = crate::fit::spec(&m.sql)?;
    let lazy = fit.as_ref().and_then(|f| f.refit_growth);
    // A fit that tolerates growth is not tied to the lots: it is refitted when its input grew enough.
    let fp = if lazy.is_some() {
        fp
    } else {
        format!("{fp}-{:016x}", hash_of(&mine))
    };
    let same = exists && st.book.matches(&m.name, &fp);
    if same && lazy.is_none() && !up_changed {
        return Ok(Outcome::Skipped);
    }
    // The growth of a fit is measured on the rows of the flat tables it is computed from, read from the Parquet
    // footers: counting the rows of its SELECT would compute the whole training set at every pass.
    let source_rows = match lazy {
        Some(_) => {
            let rows = flat_rows(conn, ctx.riot, ctx.lots, &mp.riot_closure)?;
            mark(&format!("{}: rows of its flat tables", m.name));
            Some(rows)
        }
        None => None,
    };
    if let (true, Some(growth), Some(source_rows)) = (same && !up_rebuilt, lazy, source_rows) {
        let last: Option<Option<i64>> = conn
            .query_row(
                "SELECT source_rows FROM _state_fit WHERE model = ?",
                [&m.name],
                |r| r.get(0),
            )
            .ok();
        match last {
            Some(Some(l)) if source_rows as f64 <= l as f64 * (1.0 + growth) => {
                return Ok(Outcome::Skipped)
            }
            // Fitted by a version that did not count them: the growth is counted from now on.
            Some(None) => {
                conn.execute(
                    "UPDATE _state_fit SET source_rows = ? WHERE model = ?",
                    duckdb::params![source_rows, m.name],
                )?;
                return Ok(Outcome::Skipped);
            }
            _ => {}
        }
    }
    for &t in &mp.riot_sources {
        st.set_riot(conn, ctx.riot, ctx.lots, t, RiotMode::Full, &[])?;
    }
    // An incremental model downstream is rebuilt in full when this one changes: tell when it did not.
    let before = if mp.watched && exists {
        Some(content_hash(conn, &m.name)?)
    } else {
        None
    };
    // The table, its state and its generation in one transaction: one commit per model.
    crate::db::transaction(conn, || -> Result<Outcome> {
        match fit {
            Some(spec) => {
                let groups = group_sample(st, conn, ctx, &spec)?;
                let rows = crate::fit::run(conn, &m.name, sql, &spec, groups.as_ref())?;
                conn.execute(
                    "INSERT OR REPLACE INTO _state_fit VALUES (?, ?, ?)",
                    duckdb::params![m.name, rows, source_rows],
                )?;
            }
            None => conn.execute_batch(&format!("CREATE OR REPLACE TABLE {} AS\n{sql}", m.name))?,
        }
        if before.is_some_and(|b| content_hash(conn, &m.name).is_ok_and(|a| a == b)) {
            st.book.fingerprint(&m.name, &fp);
            return Ok(Outcome::Unchanged);
        }
        st.book.computed(&m.name, &fp, true, &[]);
        Ok(Outcome::Full)
    })
}

/// An incremental model's plan, worked out once before its chunks.
struct Incremental<'a> {
    key: &'a str,
    partition: bool,
    full: bool,
    chunked: bool,
    relevant: Vec<usize>,
    upstream: Vec<usize>,
    key_cols: Vec<&'a str>,
}

/// The keys and delete decision of one chunk of an incremental pass.
struct Chunk<'a> {
    key_in: BTreeMap<&'a str, String>,
    first_seen: bool,
}

/// An incremental model: a full rebuild in arrival chunks, or the rows of the new lots only.
fn run_incremental(
    st: &mut State,
    conn: &Connection,
    ctx: &Ctx,
    key: &str,
    fp: String,
    exists: bool,
    up_rebuilt: bool,
) -> Result<Outcome> {
    let m = ctx.model();
    let mp = ctx.planned();
    let p = ctx.p;
    let partition = mp.partition;
    // A model keyed by lot is rebuilt when a table keyed by player it reads changed: its rows are not those of the
    // new lots.
    let up_other = !partition
        && mp
            .feeds
            .iter()
            .any(|&d| p.of[d].partition && st.changed.contains(&d));
    let full = !(exists && st.book.matches(&m.name, &fp)) || up_rebuilt || up_other;
    let upstream = p.incremental_upstream(ctx.i);
    // Key columns used here: the model's own and the ones of the incremental tables it reads.
    let mut key_cols: Vec<&str> = vec![key];
    key_cols.extend(upstream.iter().filter_map(|&u| p.of[u].key.as_deref()));
    key_cols.sort();
    key_cols.dedup();
    let carries = |t: usize| {
        key_cols
            .iter()
            .any(|c| has_column(&DEFS[t], keys::source(c)))
    };
    let relevant: Vec<usize> = mp
        .riot_closure
        .iter()
        .copied()
        .filter(|&t| carries(t))
        .collect();
    if relevant.is_empty() {
        bail!(
            "{}: unique_key {key:?} is not read from any of the flat tables it reads",
            m.name
        );
    }
    let none = BTreeSet::new();
    let done = if full || !exists {
        &none
    } else {
        st.book.lots.get(&m.name).unwrap_or(&none)
    };
    let todo: Vec<&String> = relevant
        .iter()
        .flat_map(|&t| table_lots(ctx.lots, DEFS[t].name))
        .filter(|l| full || !done.contains(*l))
        .collect();
    if !full && todo.is_empty() {
        return Ok(Outcome::Skipped);
    }
    mark(&format!("{}: {} lots to read", m.name, todo.len()));
    // A full rebuild of a table with arrival numbers adds `_arrival` to its rows, `FULL_CHUNK_LOTS` lots at a time
    // in arrival order, as a series of passes would: one query over every game held them all in memory and slowed
    // down faster than the games grew (out of memory at 1,000,000 games). The rows need no sort: every later chunk
    // has larger arrival numbers, so the zone maps of `_arrival` skip the others.
    let chunked = full && p.arrival(ctx.i, st.arrival);
    let chunks: Vec<Vec<&String>> = if chunked {
        full_chunks(&todo, ctx.cfg.storage.compact_lots.max(1))
    } else {
        vec![todo.clone()]
    };
    let inc = Incremental {
        key,
        partition,
        full,
        chunked,
        relevant,
        upstream,
        key_cols,
    };
    let mut steps: Vec<(&'static str, Duration)> = vec![];
    let (mut t_prep, mut t_run) = (Duration::ZERO, Duration::ZERO);
    for (ci, todo) in chunks.iter().enumerate() {
        let t0 = Instant::now();
        let chunk = prepare_chunk(st, conn, ctx, &inc, todo, chunks.len())?;
        t_prep += t0.elapsed();
        let t1 = Instant::now();
        apply_chunk(conn, st, ctx, &inc, &chunk, ci, &mut steps)?;
        if !chunked {
            st.book.computed(&m.name, &fp, full, todo);
        }
        t_run += t1.elapsed();
        if chunked {
            st.drop_masks(conn);
        }
    }
    if chunked {
        st.book.computed(&m.name, &fp, true, &todo);
    }
    if std::env::var_os("PINKWARD_TRACE").is_some() {
        let detail: Vec<String> = steps
            .iter()
            .map(|(n, d)| format!("{n} {:.0?}", d))
            .collect();
        let mem: (i64, i64) = conn
            .query_row(
                "SELECT sum(memory_usage_bytes)::BIGINT >> 20, sum(temporary_storage_bytes)::BIGINT >> 20 FROM duckdb_memory()",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or((0, 0));
        println!(
            "    [trace] {}: prep {:.0?} (views, keys, masks), run {:.0?}: {} [memory {} MB, temporary {} MB]",
            m.name,
            t_prep,
            t_run,
            detail.join(", "),
            mem.0,
            mem.1
        );
    }
    Ok(if full {
        Outcome::Full
    } else {
        Outcome::Appended(todo.len())
    })
}

/// Binds the flat tables, key sets and upstream masks one chunk reads.
fn prepare_chunk<'a>(
    st: &mut State,
    conn: &Connection,
    ctx: &Ctx,
    inc: &Incremental<'a>,
    todo: &[&String],
    chunks_len: usize,
) -> Result<Chunk<'a>> {
    let m = ctx.model();
    let mp = ctx.planned();
    let p = ctx.p;
    let key = inc.key;
    let mut key_in: BTreeMap<&'a str, String> = BTreeMap::new();
    let mut arrivals: BTreeMap<&'a str, Vec<i64>> = BTreeMap::new();
    if inc.full && !inc.chunked {
        for &t in &mp.riot_sources {
            st.set_riot(conn, ctx.riot, ctx.lots, t, RiotMode::Full, &[])?;
        }
    } else if inc.partition {
        // Every row of the keys found in the new lots: the flat tables show every lot, and the tables upstream
        // that carry the key show the rows of those keys.
        for &t in &mp.riot_sources {
            st.set_riot(conn, ctx.riot, ctx.lots, t, RiotMode::Full, &[])?;
        }
        let src = keys::source(key);
        let tables: Vec<usize> = inc
            .relevant
            .iter()
            .copied()
            .filter(|&t| has_column(&DEFS[t], src))
            .collect();
        let files: Vec<&String> = todo
            .iter()
            .copied()
            .filter(|l| {
                tables
                    .iter()
                    .any(|&t| l.starts_with(&format!("{}/", DEFS[t].name)))
            })
            .collect();
        let ks = st.keys_of(conn, ctx.riot, key, DEFS[tables[0]].name, &files)?;
        mark(&format!("{}: keys {key}", m.name));
        let db = ident(&st.db_name);
        for &u in mp.feeds.iter().filter(|&&u| p.of[u].key.is_some()) {
            let name = &p.models[u].name;
            if !st.has_column(conn, name, key)? {
                continue;
            }
            let exclude = if p.arrival(u, st.arrival) {
                " EXCLUDE (_arrival)"
            } else {
                ""
            };
            conn.execute_batch(&format!(
                "CREATE OR REPLACE TEMP VIEW {name} AS SELECT *{exclude} FROM {db}.main.{name} WHERE \"{key}\" {}",
                ks.filter
            ))?;
            st.masks.push((name.clone(), p.arrival(u, st.arrival)));
        }
        key_in.insert(key, ks.filter);
    } else {
        // The flat tables show the new lots only, and the incremental tables upstream the new keys only.
        let mode = RiotMode::Subset(hash_of(todo));
        for &t in &mp.riot_closure {
            st.set_riot(conn, ctx.riot, ctx.lots, t, mode_for(mode, todo, t), todo)?;
        }
        mark(&format!("{}: riot views", m.name));
        for &col in &inc.key_cols {
            let src = keys::source(col);
            let tables: Vec<usize> = inc
                .relevant
                .iter()
                .copied()
                .filter(|&t| has_column(&DEFS[t], src))
                .collect();
            if tables.is_empty() {
                bail!(
                    "{}: unique_key {col:?} is not read from any of the flat tables it reads",
                    m.name
                );
            }
            let files: Vec<&String> = todo
                .iter()
                .copied()
                .filter(|l| {
                    tables
                        .iter()
                        .any(|&t| l.starts_with(&format!("{}/", DEFS[t].name)))
                })
                .collect();
            let ks = st.keys_of(conn, ctx.riot, col, DEFS[tables[0]].name, &files)?;
            key_in.insert(col, ks.filter);
            arrivals.insert(col, ks.arrivals);
            mark(&format!("{}: keys {col}", m.name));
        }
        for &u in &inc.upstream {
            let (name, k) = (
                &p.models[u].name,
                p.of[u].key.as_deref().unwrap_or_default(),
            );
            let db = ident(&st.db_name);
            if inc.chunked && chunks_len == 1 {
                // A full rebuild reads every row upstream. Filtering them on the list of every arrival number
                // kept them all but made the plans slower and hungrier (`fight_player_phase` ran out of memory
                // at 1,000,000 games).
                st.hide_arrival(conn, name);
            } else if inc.chunked {
                // A chunk is a run of consecutive lots: the rows upstream that arrived with it are a range.
                let (lo, hi) = arrivals[k]
                    .iter()
                    .fold((i64::MAX, i64::MIN), |(lo, hi), &a| (lo.min(a), hi.max(a)));
                conn.execute_batch(&format!(
                    "CREATE OR REPLACE TEMP VIEW {name} AS SELECT * EXCLUDE (_arrival) FROM {db}.main.{name} WHERE _arrival BETWEEN {lo} AND {hi}"
                ))?;
            } else if st.arrival {
                // The rows of the new keys are the rows that arrived with the new lots: a range of the table.
                let list = arrivals[k]
                    .iter()
                    .map(|a| a.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                conn.execute_batch(&format!(
                    "CREATE OR REPLACE TEMP VIEW {name} AS SELECT * EXCLUDE (_arrival) FROM {db}.main.{name} WHERE _arrival IN ({list})"
                ))?;
            } else {
                conn.execute_batch(&format!(
                    "CREATE OR REPLACE TEMP VIEW {name} AS SELECT * FROM {db}.main.{name} WHERE \"{k}\" {filter}",
                    filter = key_in[k]
                ))?;
            }
            st.masks.push((name.clone(), st.arrival));
        }
    }
    // A match is never collected twice: the delete is skipped when these lots are where the keys first came.
    let first_seen = if inc.full || inc.partition {
        false
    } else {
        let id = (key.to_string(), hash_of(todo));
        match st.first_seen.get(&id) {
            Some(&f) => f,
            None => {
                let f = keys_first_seen(conn, key, todo)?;
                st.first_seen.insert(id, f);
                f
            }
        }
    };
    Ok(Chunk { key_in, first_seen })
}

/// Runs the chunk's query in one transaction and records its steps.
fn apply_chunk(
    conn: &Connection,
    st: &State,
    ctx: &Ctx,
    inc: &Incremental,
    chunk: &Chunk,
    ci: usize,
    steps: &mut Vec<(&'static str, Duration)>,
) -> Result<()> {
    let m = ctx.model();
    let sql = ctx.planned().sql.as_str();
    let key = inc.key;
    let full = inc.full;
    let chunked = inc.chunked;
    let partition = inc.partition;
    let db_name = &st.db_name;
    let arrival = st.arrival;
    crate::db::transaction(conn, || -> Result<()> {
        let db = ident(db_name);
        // With an arrival number, the zone maps of `_arrival` skip everything but the new rows.
        let with_arrival = |sql: &str| {
            if partition {
                // Only the rows of the keys: the SELECT may compute others, from the tables it reads in full.
                format!(
                    "SELECT * FROM ({sql}) WHERE \"{key}\" {}",
                    chunk.key_in[key]
                )
            } else if arrival && chunked {
                // A scalar lookup, not a LEFT JOIN: the tables written earlier in the pass (in its transaction)
                // have no statistics, the model's rows are estimated at a few, and the join was turned around to
                // build its hash table on them (6.5 s of the 13 s of a chunk of `lane_firsts`, 100,000 games).
                // On the few games of a lot the join is the cheaper plan.
                format!(
                    "SELECT s.*, coalesce((SELECT a.a FROM _arr_{key} a WHERE a.k = s.\"{key}\"), 0) AS _arrival FROM ({sql}) s"
                )
            } else if arrival {
                format!(
                    "SELECT s.*, coalesce(a.a, 0) AS _arrival FROM ({sql}) s LEFT JOIN _arr_{key} a ON s.\"{key}\" = a.k"
                )
            } else {
                sql.to_string()
            }
        };
        if full && !chunked {
            let t = Instant::now();
            conn.execute_batch(&format!("CREATE OR REPLACE TABLE {} AS\n{sql}", m.name))?;
            steps.push(("create", t.elapsed()));
        } else if chunked && ci == 0 {
            let t = Instant::now();
            conn.execute_batch(&format!(
                "CREATE OR REPLACE TABLE {} AS\n{}",
                m.name,
                with_arrival(sql)
            ))?;
            steps.push(("create", t.elapsed()));
        } else if chunked {
            // Nothing to delete: the chunk is appended straight from its query.
            let t = Instant::now();
            conn.execute_batch(&format!(
                "INSERT INTO {db}.main.{name} BY NAME\n{}",
                with_arrival(sql),
                name = m.name
            ))?;
            steps.push(("insert", t.elapsed()));
        } else {
            let t = Instant::now();
            conn.execute_batch(&format!(
                "CREATE OR REPLACE TEMP TABLE _new AS\n{}",
                with_arrival(sql)
            ))?;
            steps.push(("compute", t.elapsed()));
            let t = Instant::now();
            if !chunked && !chunk.first_seen {
                conn.execute_batch(&format!(
                    "DELETE FROM {db}.main.{name} WHERE {key} {filter}",
                    name = m.name,
                    filter = chunk
                        .key_in
                        .get(key)
                        .cloned()
                        .unwrap_or_else(|| format!("IN (SELECT {key} FROM _new)"))
                ))?;
            }
            steps.push(("delete", t.elapsed()));
            let t = Instant::now();
            conn.execute_batch(&format!(
                "INSERT INTO {db}.main.{name} BY NAME SELECT * FROM _new; DROP TABLE _new;",
                name = m.name
            ))?;
            steps.push(("insert", t.elapsed()));
        }
        if partition {
            moved(conn, &m.name, key, !full)?;
        }
        Ok(())
    })
}

/// A fit with `max_rows` samples whole groups of its first key (`match_key`): the incremental tables keyed by it that
/// it reads (directly or through views). `None` when it reads none.
fn group_sample(
    st: &State,
    conn: &Connection,
    ctx: &Ctx,
    spec: &crate::fit::FitSpec,
) -> Result<Option<crate::fit::GroupSample>> {
    let p = ctx.p;
    let Some(key) = spec.keys.first().filter(|_| spec.max_rows.is_some()) else {
        return Ok(None);
    };
    let tables: Vec<(String, bool)> = ctx
        .planned()
        .feeds
        .iter()
        .filter(|&&u| p.of[u].key.as_deref() == Some(key.as_str()) && !p.of[u].partition)
        .map(|&u| (p.models[u].name.clone(), p.arrival(u, st.arrival)))
        .collect();
    if tables.is_empty() {
        return Ok(None);
    }
    let db = ident(&st.db_name);
    // The keys are counted in the smallest of the tables.
    let names = tables
        .iter()
        .map(|(n, _)| lit(n))
        .collect::<Vec<_>>()
        .join(", ");
    let smallest: String = conn.query_row(
        &format!(
            "SELECT table_name FROM duckdb_tables() WHERE database_name = ? AND schema_name = 'main' AND table_name IN ({names})
             ORDER BY estimated_size, table_name LIMIT 1"
        ),
        [&st.db_name],
        |r| r.get(0),
    )?;
    let groups: i64 = conn.query_row(
        &format!("SELECT count(DISTINCT \"{key}\") FROM {db}.main.{smallest}"),
        [],
        |r| r.get(0),
    )?;
    Ok(Some(crate::fit::GroupSample {
        key: key.clone(),
        db: st.db_name.clone(),
        tables,
        groups,
    }))
}

/// Lots rebuilt in one query by a full rebuild with arrival numbers (about 100,000 games: well within
/// `memory_limit` for every model).
const FULL_CHUNK_LOTS: usize = 1000;

/// The lots of a full rebuild in runs of consecutive lots of about `FULL_CHUNK_LOTS`, in arrival order, every table's
/// file of a lot in the same run. A merged file (`lot-<first>+<last>`) weighs `merged` lots.
fn full_chunks<'a>(todo: &[&'a String], merged: usize) -> Vec<Vec<&'a String>> {
    let name = |l: &str| l.rsplit('/').next().unwrap_or(l).to_string();
    let mut by_lot: BTreeMap<String, Vec<&'a String>> = BTreeMap::new();
    for &l in todo {
        by_lot.entry(name(l)).or_default().push(l);
    }
    let mut out: Vec<Vec<&'a String>> = vec![];
    let mut load = 0;
    for (lot, files) in by_lot {
        let w = if lot.contains('+') { merged } else { 1 };
        if out.is_empty() || load + w > FULL_CHUNK_LOTS {
            out.push(vec![]);
            load = 0;
        }
        load += w;
        out.last_mut().expect("a chunk").extend(files);
    }
    if out.is_empty() {
        out.push(vec![]);
    }
    out
}
