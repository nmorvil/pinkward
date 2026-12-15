//! Transform pass: the SQL models in `transforms/` and their incremental state.
//!
//! - `model.rs`: model headers (`-- materialized`, `-- unique_key`, `-- threads`),
//!   SQL references, discovery and dependency order.
//! - `flat.rs`: flat Parquet lots, their `riot_*` views, database setup and shared helpers.
//! - `plan.rs`: the pass plan and each model's outcome.
//! - `state.rs`: pass state, the model book (`_state_*`), masks and key sets.
//! - `step.rs`: running one model (skip, rebuild, append, arrival chunks).
//! - `run.rs`: pass entry points and the watch loop.
//! - `tests.rs`, `tests/incremental.rs`: end-to-end and incremental pass tests.

mod flat;
mod model;
mod plan;
mod run;
mod state;
mod step;

#[cfg(test)]
mod tests;

pub(crate) use flat::table_lots;
pub(crate) use flat::{list_lots, riot_views, table_exists};
pub(crate) use model::references;
pub use model::strip_sql;
#[allow(unused_imports)]
pub use model::{discover, topo_sort, Materialized, Model};
#[allow(unused_imports)]
pub(crate) use plan::Outcome;
#[allow(unused_imports)]
pub(crate) use run::run_pass_report;
pub use run::{run, run_once};

use std::time::Instant;

/// `PINKWARD_TRACE=1`: prints `[trace] +<ms> <what>`, the time since the process started, at the steps of a pass.
pub(crate) fn mark(what: &str) {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let start = *START.get_or_init(Instant::now);
    if std::env::var_os("PINKWARD_TRACE").is_some() {
        println!("    [trace] +{} ms {what}", start.elapsed().as_millis());
    }
}
