mod check;
mod collect;
mod config;
mod db;
mod fit;
mod flatten;
mod forget;
mod hash;
mod health;
mod keys;
mod metrics;
mod prune;
mod ratings;
mod riot;
mod serve;
mod sql;
mod storage;
mod texts;
mod transform;

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "pinkward", about = "SoloQ scouting lab")]
struct Cli {
    #[arg(long, short, default_value = "pinkward.toml")]
    config: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// One collection pass over the tracked players and leagues
    Collect {
        /// Keep collecting, one pass every `interval_minutes`
        #[arg(long)]
        watch: bool,
    },
    /// List the configured leagues now (every tier, divisions included), without collecting matches
    Leagues,
    /// Remove the games with no player of the configured leagues from the flat tables (stop the collection first)
    Prune {
        /// Only count the games and the disk space
        #[arg(long)]
        dry_run: bool,
        /// Remove the games started more than this many days ago instead (the leagues are not looked at)
        #[arg(long)]
        older_than_days: Option<u64>,
    },
    /// Fetch the Data Dragon item list (only if its version is new)
    Items,
    /// Check transforms/, metrics/ and ratings/ (headers, names, dependencies, weights) without computing anything
    Check {
        /// The project folder (the one with transforms/, metrics/ and ratings/)
        #[arg(long, default_value = ".")]
        dir: PathBuf,
    },
    /// Rebuild every table from transforms/ and metrics/
    Transform {
        #[arg(long)]
        watch: bool,
    },
    /// Merge runs of consecutive Parquet lots into one file per table (stop the collection first)
    Compact {
        /// Lots merged into each file
        #[arg(long, default_value_t = 50)]
        lots_per_file: usize,
    },
    /// HTTP API
    Serve,
    /// Serve the built front end with the bundled sample data (no config, database or Riot key)
    Demo {
        /// Address to listen on (default 0.0.0.0:8080, or PINKWARD_ADDR)
        #[arg(long)]
        addr: Option<String>,
    },
    /// Run one SQL statement on the database and print the rows (`EXPLAIN ANALYZE ...` to profile a query)
    Sql {
        sql: String,
        /// Run it this many times and print each duration on stderr (rows are printed once)
        #[arg(long, default_value_t = 1)]
        repeat: usize,
        /// `SET threads` before running
        #[arg(long)]
        threads: Option<u32>,
        /// Statements run first (e.g. `SET disabled_optimizers = 'x'`)
        #[arg(long)]
        setup: Option<String>,
    },
    /// Erase a player (puuid or Riot ID) from the data and keep them from being collected again
    Forget { player: String },
    /// Collect, transform and serve, forever
    Run {
        /// Do not serve the API and the front end (collect and transform only, for a separate `serve` process)
        #[arg(long)]
        no_serve: bool,
    },
}

/// One collection pass, recorded for `/api/health`.
async fn collect_pass(cfg: &config::Config, db: &db::Db) {
    let pass = health::start(health::Kind::Collect);
    match collect::run_once(cfg, db).await {
        Ok(()) => pass.ok(),
        Err(e) => {
            if e.downcast_ref::<collect::DiskLow>().is_some() {
                tracing::warn!("{e:#}");
            } else {
                tracing::error!("collect failed: {e:#}");
            }
            pass.failed(&e);
        }
    }
}

/// One transform pass, recorded for `/api/health`.
async fn transform_pass(cfg: &config::Config, db: &db::Db) {
    let pass = health::start(health::Kind::Transform);
    match transform::run(cfg, db, false).await {
        Ok(()) => {
            pass.ok();
            health::ranked(last_run_at(db, "ranking"));
        }
        Err(e) => {
            tracing::error!("transform failed: {e:#}");
            pass.failed(&e);
        }
    }
}

/// The end of the last transform pass that ran `model` (`checkpoint`: any pass; `ranking`), recorded in the database
/// (`_run_stats`), for `/api/health`.
fn last_run_at(db: &db::Db, model: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    db.read(|c| {
        Ok(c.query_row(
            "SELECT epoch_us(max(run_at)) FROM _run_stats WHERE model = ?",
            [model],
            |r| r.get::<_, Option<i64>>(0),
        )?)
    })
    .ok()
    .flatten()
    .and_then(chrono::DateTime::from_timestamp_micros)
}

/// Before a pass: removes the games older than `storage.retention_days` once the oldest is a week past it.
fn auto_retention(cfg: &config::Config, db: &db::Db) {
    if let Err(e) = prune::retention(cfg, db) {
        tracing::error!("retention failed: {e:#}");
    }
}

/// After a pass: merge the lots the models have computed (`storage.compact_lots`).
fn auto_compact(cfg: &config::Config, db: &db::Db) {
    if cfg.storage.compact_lots >= 2 {
        if let Err(e) = storage::compact_computed(cfg, db) {
            tracing::error!("compaction failed: {e:#}");
        }
    }
}

/// Sleeps `interval_minutes`, or until the Riot API key differs from `key` (the one the last pass started with): a
/// replaced key is used at once instead of after a full interval.
async fn wait_next_pass(cfg: &config::Config, key: Option<String>) {
    use std::time::Duration;
    let end = tokio::time::Instant::now() + Duration::from_secs(cfg.collect.interval_minutes * 60);
    loop {
        let left = end.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            return;
        }
        tokio::time::sleep(left.min(Duration::from_secs(10))).await;
        let current = riot::read_key();
        if current.is_some() && current != key {
            tracing::info!("new Riot API key: starting a pass");
            return;
        }
    }
}

fn init_logging() {
    use tracing_subscriber::EnvFilter;
    let trace = std::env::var_os("PINKWARD_TRACE").is_some();
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        if trace {
            EnvFilter::new("warn,pinkward=debug")
        } else {
            EnvFilter::new("warn,pinkward=info")
        }
    });
    let json =
        std::env::var("PINKWARD_LOG_FORMAT").is_ok_and(|v| v.trim().eq_ignore_ascii_case("json"));
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr);
    if json {
        builder.json().init();
    } else {
        builder.init();
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    init_logging();
    transform::mark("start");
    let cli = Cli::parse();
    if let Cmd::Check { dir } = &cli.cmd {
        // Before the database is opened: it can run while an instance is running.
        return check::run(dir, &cli.config);
    }
    if let Cmd::Demo { addr } = &cli.cmd {
        let addr = addr
            .clone()
            .or_else(|| std::env::var("PINKWARD_ADDR").ok())
            .filter(|a| !a.trim().is_empty())
            .unwrap_or_else(|| serve::DEFAULT_ADDR.to_string());
        return serve::run_demo(&addr).await;
    }
    let cfg = config::Config::load(&cli.config)?;
    std::fs::create_dir_all(cfg.riot_dir())?;
    let db = db::Db::open(&cfg)?;
    health::init(
        &cfg.riot_dir(),
        cfg.storage.min_free_gb,
        last_run_at(&db, "checkpoint"),
        last_run_at(&db, "ranking"),
    );
    match cli.cmd {
        Cmd::Check { dir } => check::run(&dir, &cli.config),
        Cmd::Collect { watch: false } => collect::run_once(&cfg, &db).await,
        Cmd::Collect { watch: true } => loop {
            let key = riot::read_key();
            auto_retention(&cfg, &db);
            collect_pass(&cfg, &db).await;
            auto_compact(&cfg, &db);
            wait_next_pass(&cfg, key).await;
        },
        Cmd::Items => {
            match collect::refresh_items(&cfg, &db).await? {
                Some(v) => println!("items of version {v} collected"),
                None => println!("items already up to date"),
            }
            Ok(())
        }
        Cmd::Leagues => {
            let riot = riot::Riot::new(&cfg)?;
            let t = std::time::Instant::now();
            let apex = collect::list_leagues(&cfg, &db, &riot, true).await?;
            println!(
                "{} apex players; {} requests in {:.0?}",
                apex.len(),
                riot.request_count(),
                t.elapsed()
            );
            Ok(())
        }
        Cmd::Prune {
            dry_run,
            older_than_days,
        } => prune::run(
            &cfg,
            &db,
            dry_run,
            older_than_days
                .map(prune::Criterion::OlderThanDays)
                .unwrap_or(prune::Criterion::Leagues),
        ),
        Cmd::Forget { player } => {
            forget::run(&cfg, &db, &player)?;
            transform::run_once(
                &cfg,
                &db,
                std::path::Path::new("transforms"),
                std::path::Path::new("metrics"),
            )?;
            Ok(())
        }
        Cmd::Transform { watch } => {
            let r = transform::run(&cfg, &db, watch).await;
            let wal = std::fs::metadata(format!("{}.wal", cfg.db_path().display()))
                .map_or(0, |m| m.len());
            transform::mark(&format!("closing, {} MB of WAL to checkpoint", wal >> 20));
            drop(db);
            transform::mark("closed");
            r
        }
        Cmd::Compact { lots_per_file } => storage::compact(&cfg, &db, lots_per_file),
        Cmd::Serve => serve::run(cfg, db).await,
        Cmd::Demo { .. } => Ok(()),
        Cmd::Sql {
            sql,
            repeat,
            threads,
            setup,
        } => db.write(|conn| {
            if let Some(setup) = setup {
                conn.execute_batch(&setup)?;
            }
            if let Some(n) = threads {
                conn.execute_batch(&format!("SET threads = {n}"))?;
            }
            let rounds = repeat.max(1);
            for round in 0..rounds {
                let last = round + 1 == rounds;
                let t = std::time::Instant::now();
                let mut stmt = conn.prepare(&sql)?;
                let mut rows = stmt.query([])?;
                while let Some(row) = rows.next()? {
                    if !last {
                        continue;
                    }
                    let n = row.as_ref().column_count();
                    let cells = (0..n)
                        .map(|i| match row.get_ref(i)? {
                            duckdb::types::ValueRef::Text(t) => {
                                Ok(String::from_utf8_lossy(t).into_owned())
                            }
                            v => Ok(format!("{v:?}")),
                        })
                        .collect::<Result<Vec<_>>>()?;
                    println!("{}", cells.join("\t"));
                }
                if rounds > 1 {
                    tracing::info!(round, elapsed = ?t.elapsed(), "sql duration");
                }
            }
            Ok(())
        }),
        Cmd::Run { no_serve } => {
            let api = (!no_serve).then(|| tokio::spawn(serve::run(cfg.clone(), db.clone())));
            loop {
                let key = riot::read_key();
                auto_retention(&cfg, &db);
                collect_pass(&cfg, &db).await;
                transform_pass(&cfg, &db).await;
                auto_compact(&cfg, &db);
                if let Some(api) = &api {
                    if api.is_finished() {
                        break;
                    }
                }
                wait_next_pass(&cfg, key).await;
            }
            if let Some(api) = api {
                return api.await?;
            }
            Ok(())
        }
    }
}
