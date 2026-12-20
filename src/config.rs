use anyhow::{Context, Result};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    pub platform: String,
    pub region: String,
    pub collect: Collect,
    pub storage: Storage,
    pub serve: Serve,
    #[serde(default)]
    pub params: BTreeMap<String, toml::Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Collect {
    pub queue: u32,
    pub history_days: u32,
    pub max_share: f64,
    pub lot_size: usize,
    pub interval_minutes: u64,
    #[serde(default = "default_concurrency")]
    pub concurrency: usize,
    #[serde(default)]
    pub players: Vec<String>,
    /// Ranked solo tiers whose players are collected (`CHALLENGER`, `GRANDMASTER`, `MASTER`, `DIAMOND`...). An apex
    /// tier is listed at every pass and all its players are collected; any other tier is listed (all its divisions)
    /// every `league_refresh_hours`, and its players are collected `crawl_per_pass` at a time. `prune` keeps the games
    /// with a player of one of these tiers.
    #[serde(default)]
    pub leagues: Vec<String>,
    /// Per pass, up to this many players of the non-apex `leagues` (never listed first, then the longest unlisted)
    #[serde(default)]
    pub crawl_per_pass: usize,
    /// Non-apex leagues are listed again when their last complete list is older than this
    #[serde(default = "default_league_refresh_hours")]
    pub league_refresh_hours: u64,
}

fn default_concurrency() -> usize {
    32
}

fn default_league_refresh_hours() -> u64 {
    24
}

#[derive(Debug, Clone, Deserialize)]
pub struct Storage {
    pub dir: PathBuf,
    /// DuckDB spills to `<dir>/tmp` beyond this
    #[serde(default = "default_memory_limit")]
    pub memory_limit: String,
    /// Incremental tables carry an `_arrival` column (the timestamp of the lot a row came in) and are written in
    /// that order: the models upstream of a new lot are then read by range instead of by key.
    #[serde(default = "default_arrival")]
    pub arrival: bool,
    /// `run` and `collect --watch` merge every this many consecutive lots of a flat table once the models have
    /// computed them (`pinkward compact`). 0 turns it off.
    #[serde(default = "default_compact_lots")]
    pub compact_lots: usize,
    /// The collection pauses (nothing is deleted) while the file system of `dir` has less than this many GB free;
    /// the transforms and the API go on. 0 turns it off.
    #[serde(default = "default_min_free_gb")]
    pub min_free_gb: f64,
    /// Games started more than this many days ago are removed from the flat tables (`pinkward prune
    /// --older-than-days`). `run` and `collect --watch` do it once the oldest game is `RETENTION_SLACK_DAYS` past it,
    /// so the full rebuild that follows a prune happens about once a week. 0 keeps every game.
    #[serde(default)]
    pub retention_days: u64,
}

fn default_min_free_gb() -> f64 {
    10.0
}

fn default_arrival() -> bool {
    true
}

fn default_compact_lots() -> usize {
    50
}

fn default_memory_limit() -> String {
    "4GB".into()
}

#[derive(Debug, Clone, Deserialize)]
pub struct Serve {
    pub addr: String,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    }

    /// Flat Riot tables, one Parquet lot per table: `riot/<table>/date=<day>/lot-<timestamp>.parquet`.
    pub fn riot_dir(&self) -> PathBuf {
        self.storage.dir.join("riot")
    }

    pub fn db_path(&self) -> PathBuf {
        self.storage.dir.join("pinkward.duckdb")
    }

    /// The params as the models, metrics and ratings are computed from: a change rebuilds them. The params the engine
    /// reads for itself are left out (changing how often it ranks computes nothing again).
    pub fn params_sig(&self) -> String {
        let computed: BTreeMap<&String, &toml::Value> = self
            .params
            .iter()
            .filter(|(k, _)| !ENGINE_PARAMS.contains(&k.as_str()))
            .collect();
        format!("{computed:?}")
    }

    /// The params these SQL texts read (`getvariable('x')`), as their fingerprints see them: changing a param rebuilds
    /// only the models and metrics that read it.
    pub fn params_read<'a>(&self, sqls: impl IntoIterator<Item = &'a str>) -> String {
        let names: std::collections::BTreeSet<String> = sqls
            .into_iter()
            .flat_map(crate::transform::variables)
            .collect();
        let read: BTreeMap<&String, &toml::Value> = self
            .params
            .iter()
            .filter(|(k, _)| names.contains(*k) && !ENGINE_PARAMS.contains(&k.as_str()))
            .collect();
        format!("{read:?}")
    }

    /// `[params] rank_interval_minutes`: the players are ranked again (references, percentiles, ratings, list) at
    /// most this often; 0 (or absent) ranks at every pass.
    pub fn rank_interval_minutes(&self) -> Result<u64> {
        match self.params.get("rank_interval_minutes") {
            None => Ok(0),
            Some(v) => v
                .as_integer()
                .and_then(|n| u64::try_from(n).ok())
                .with_context(|| format!("rank_interval_minutes: {v} is not a number of minutes")),
        }
    }
}

/// `[params]` read by the engine, not by the SQL: they are not part of what anything is computed from.
const ENGINE_PARAMS: [&str; 1] = ["rank_interval_minutes"];
