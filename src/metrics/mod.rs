//! Metrics: parsing metric SQL files, computing their values and their percentiles.
//!
//! - `model`: [`Metric`] and the header parser ([`parse_metric`], [`load`]).
//! - `sql`: SQL fragments and small query helpers shared by the stages.
//! - `state`: the `_state_metrics` key-value state and the metric signatures.
//! - `masks`: temporary views that show only the new rows of incremental tables.
//! - `runs`: sorted runs (`_run`) of the tables keyed by player.
//! - `stage`: the metrics pass itself ([`build_stage`]).
//! - `aggregate`: player averages, references, champion metrics, percentiles and periods.
//! - `reports`: the `player_list` table and the pass history (`_run_stats`).
//! - `fixture`: the shared test fixture (tests only).

mod aggregate;
mod masks;
mod model;
mod reports;
mod runs;
mod sql;
mod stage;
mod state;

#[allow(unused_imports)]
pub use model::Translation;
pub use model::{load, parse_header, parse_metric, Direction, Grain, Metric, CATEGORIES};
pub use reports::{player_list, record_runs};
pub use runs::migrate_runs;
pub use sql::{score_sql, since, PERCENTILE_SQL};
#[allow(unused_imports)]
pub use sql::{DEFAULT_PERIODS, NOW};
#[allow(unused_imports)]
pub use stage::StageOut;
#[cfg(test)]
pub use stage::{build, build_rated};
pub use stage::{build_stage, Deps, Run, Stage, NO_SCORES};
#[allow(unused_imports)]
pub(crate) use state::{state_read, state_table, state_write, state_write_all};

#[cfg(test)]
pub mod fixture;
#[cfg(test)]
mod tests;
