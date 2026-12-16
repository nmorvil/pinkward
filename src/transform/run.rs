//! The transform pass entry points and the watch loop.

use super::{
    flat::{list_lots, setup},
    mark,
    model::{discover, topo_sort},
    plan::{Outcome, Plan},
    state::{Book, RiotMode, State},
    step::step,
};
use crate::{config::Config, db::Db, flatten::DEFS, metrics, ratings, texts};
use anyhow::{Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::{Duration, Instant},
};

const TRANSFORMS_DIR: &str = "transforms";
const METRICS_DIR: &str = "metrics";
const CONFIG_FILE: &str = "pinkward.toml";

/// One pass: params, transforms in dependency order, then metrics.
/// A model with a `unique_key` only computes the rows of the lots it has not seen yet, unless its SQL, the params or
/// an upstream table that is not incremental changed.
pub fn run_once(cfg: &Config, db: &Db, transforms_dir: &Path, metrics_dir: &Path) -> Result<()> {
    run_pass_report(cfg, db, transforms_dir, metrics_dir).map(|_| ())
}

pub(crate) fn run_pass_report(
    cfg: &Config,
    db: &Db,
    transforms_dir: &Path,
    metrics_dir: &Path,
) -> Result<Vec<(String, Outcome)>> {
    let models = discover(transforms_dir)?;
    let order = topo_sort(&models)?;
    let plan = Plan::new(&models, &order)?;
    let (metric_list, categories, translations) = metrics::load_catalog(metrics_dir)?;
    let rating_list = ratings::load(
        &metrics_dir.with_file_name("ratings"),
        &metric_list,
        &translations,
    )?;
    let riot = cfg.riot_dir();
    let db_name: String = db.write(|conn| {
        setup(conn, cfg)?;
        Ok(conn.query_row("SELECT current_database()", [], |r| r.get(0))?)
    })?;
    let lots = list_lots(&riot);
    mark("setup");
    let mut st = State {
        db_name,
        riot: vec![None; DEFS.len()],
        changed: BTreeSet::new(),
        rebuilt: BTreeSet::new(),
        masks: vec![],
        lots_read: BTreeMap::new(),
        key_sets: BTreeMap::new(),
        first_seen: BTreeMap::new(),
        columns: BTreeMap::new(),
        book: db.read(Book::read)?,
        arrival: cfg.storage.arrival,
    };
    let started = Instant::now();
    let mut report = vec![];
    let mut runs: Vec<metrics::Run> = vec![];
    // The whole pass is one transaction: one commit (each model and stage would otherwise commit, and wait for the
    // disk, on its own), and the API sees the models, metrics and ratings of a pass change together. A failure
    // rolls the pass back: the next one starts from the last that succeeded.
    db.transaction(|| -> Result<()> {
        for i in order {
            let m = &models[i];
            let t = Instant::now();
            let outcome = db
                .write(|conn| {
                    if let Some(n) = m.threads() {
                        conn.execute_batch(&format!("SET threads = {n}"))?;
                    }
                    let res = step(&mut st, conn, &plan, i, cfg, &riot, &lots);
                    st.drop_masks(conn);
                    if plan.arrival(i, st.arrival) && res.is_ok() {
                        st.hide_arrival(conn, &m.name);
                    }
                    if m.threads().is_some() {
                        conn.execute_batch("RESET threads")?;
                    }
                    res
                })
                .with_context(|| format!("transform {} failed", m.path.display()))?;
            match outcome {
                Outcome::Full => {
                    st.changed.insert(i);
                    st.rebuilt.insert(i);
                }
                Outcome::Appended(_) => {
                    st.changed.insert(i);
                }
                _ => {}
            }
            let rows = if outcome == Outcome::View {
                tracing::info!(model = %m.name, "view");
                None
            } else {
                let rows = db.read(|c| {
                    Ok(
                        c.query_row(&format!("SELECT count(*) FROM {}", m.name), [], |r| {
                            r.get::<_, i64>(0)
                        })?,
                    )
                })?;
                match &outcome {
                    Outcome::Full => {
                        tracing::info!("{}: {rows} rows, rebuilt ({:.1?})", m.name, t.elapsed())
                    }
                    Outcome::Unchanged => tracing::info!(
                        "{}: {rows} rows, rebuilt, unchanged ({:.1?})",
                        m.name,
                        t.elapsed()
                    ),
                    Outcome::Appended(n) => {
                        tracing::info!("{}: {rows} rows, +{n} lots ({:.1?})", m.name, t.elapsed())
                    }
                    _ => tracing::info!("{}: {rows} rows, up to date", m.name),
                }
                Some(rows)
            };
            let kind = match outcome {
                Outcome::Full => Some("full"),
                Outcome::Unchanged => Some("unchanged"),
                Outcome::Appended(_) => Some("appended"),
                _ => None,
            };
            if let Some(kind) = kind {
                runs.push(metrics::Run {
                    model: m.name.clone(),
                    outcome: kind,
                    ms: t.elapsed().as_secs_f64() * 1000.0,
                    rows,
                });
            }
            report.push((m.name.clone(), outcome));
        }
        // The views of the models read the flat tables by name, when they are queried. A pass leaves those bound to
        // the lots of its last model (some, or none): the ones the metrics read (directly or through views) are bound
        // to all their lots again. Binding every table at the end of every pass cost 45 s on 10,000 lots, for nobody:
        // the next pass binds each table to what each model reads.
        db.write(|conn| {
            st.book.write(conn)?;
            st.drop_keys(conn);
            for t in plan.metric_riot(&metric_list) {
                st.set_riot(conn, &riot, &lots, t, RiotMode::Full, &[])?;
            }
            Ok(())
        })?;
        tracing::info!(elapsed = ?started.elapsed(), "transforms");
        mark("transforms");
        let deps = plan.metric_deps(&metric_list);
        let params = metric_list
            .iter()
            .zip(&deps)
            .map(|(m, d)| {
                cfg.params_read(
                    std::iter::once(m.sql.as_str()).chain(d.views.iter().map(String::as_str)),
                )
            })
            .collect();
        let stage = metrics::Stage {
            deps: &deps,
            params,
            db_name: st.db_name.clone(),
            arrival: cfg.storage.arrival,
            rank_interval_us: cfg.rank_interval_minutes()? as i64 * 60_000_000,
            ratings_sig: ratings::signature(&rating_list, &cfg.params_sig()),
        };
        let mut out = metrics::build_stage(
            db,
            &metric_list,
            Some(&stage),
            &ratings::weighted(&rating_list),
        )?;
        runs.extend(std::mem::take(&mut out.runs));
        db.write(|conn| texts::write_categories(conn, &categories))?;
        // Ratings weigh the metrics' percentiles: without metrics there is nothing to rate.
        if !metric_list.is_empty() {
            runs.push(ratings::build_stage(
                db,
                &rating_list,
                &stage.ratings_sig,
                &out,
            )?);
        }
        Ok(())
    })?;
    mark("ratings, pass committed");
    // The pass leaves the database checkpointed: the WAL does not grow from pass to pass and a restart does not replay
    // it. DuckDB merges small row groups (vacuum) only once they are on disk, at the checkpoint after the one that
    // wrote them, and 100 of them at most: left to the next pass, the merge of the row groups a full pass wrote costs
    // that pass 0.5 to 1 s on perf-check. So the history of the pass is written between two checkpoints, and the second
    // one merges what the first wrote. An API request in progress can make a checkpoint fail: the next pass does it.
    let t = Instant::now();
    let checkpoint = |vacuum: &str| -> Result<()> {
        db.write(|c| {
            Ok(c.execute_batch(&format!(
                "SET max_vacuum_tasks = {vacuum}; CHECKPOINT; RESET max_vacuum_tasks;"
            ))?)
        })
    };
    let first = checkpoint("100");
    mark("checkpoint");
    runs.push(metrics::Run {
        model: "checkpoint".into(),
        outcome: "full",
        ms: t.elapsed().as_secs_f64() * 1000.0,
        rows: None,
    });
    metrics::record_runs(db, &runs)?;
    mark("run stats");
    if let Err(e) = first.and_then(|_| checkpoint("1000000")) {
        let _ = db.write(|c| Ok(c.execute_batch("RESET max_vacuum_tasks")?));
        tracing::warn!("checkpoint postponed: {e:#}");
    }
    mark("vacuum");
    Ok(report)
}

async fn run_pass(cfg: Config, db: Db) -> Result<()> {
    crate::check::validate(Path::new("."), Some(&cfg.params))?;
    tokio::task::spawn_blocking(move || {
        run_once(&cfg, &db, Path::new(TRANSFORMS_DIR), Path::new(METRICS_DIR))
    })
    .await?
}

pub async fn run(cfg: &Config, db: &Db, watch: bool) -> Result<()> {
    if !watch {
        return run_pass(cfg.clone(), db.clone()).await;
    }
    use notify::{RecursiveMode, Watcher};
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if res.is_ok_and(|ev| !ev.kind.is_access()) {
            let _ = tx.send(());
        }
    })?;
    watcher.watch(Path::new(TRANSFORMS_DIR), RecursiveMode::Recursive)?;
    watcher.watch(Path::new(METRICS_DIR), RecursiveMode::Recursive)?;
    for dir in ["ratings", "i18n"] {
        if Path::new(dir).is_dir() {
            watcher.watch(Path::new(dir), RecursiveMode::Recursive)?;
        }
    }
    if Path::new(CONFIG_FILE).exists() {
        watcher.watch(Path::new(CONFIG_FILE), RecursiveMode::NonRecursive)?;
    }
    let mut cfg = cfg.clone();
    loop {
        if let Err(e) = run_pass(cfg.clone(), db.clone()).await {
            tracing::error!("transform failed: {e:#}");
        }
        tracing::info!(
            "watching {TRANSFORMS_DIR}/, {METRICS_DIR}/, ratings/, i18n/ and {CONFIG_FILE}"
        );
        while rx.try_recv().is_ok() {}
        if rx.recv().await.is_none() {
            return Ok(());
        }
        while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(300), rx.recv()).await {}
        match Config::load(Path::new(CONFIG_FILE)) {
            Ok(c) => cfg = c,
            Err(e) => tracing::warn!("keeping previous config: {e:#}"),
        }
    }
}
