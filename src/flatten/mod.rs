//! Riot JSON → flat typed tables (`riot_*`), flattened at collection time and written as Parquet lots.
//!
//! Columns are not listed by hand: every leaf field becomes a column named after its path joined by `_`
//! (`challenges_kda`, `damageStats_totalDamageDone`). Types are inferred per batch from the values seen;
//! a field Riot adds later is just one more column, and lots with different schemas are read together
//! with `union_by_name`.
//!
//! Module layout:
//! - `defs.rs`: table definitions, extra key columns and column kinds.
//! - `cells.rs`: value cells, string interning and Arrow array building.
//! - `table.rs`: one table's field tree, columns and record batch.
//! - `batch.rs`: one collection lot's documents, flattened and written as Parquet files.
//! - `tests.rs`: flattening tests across fixtures, value types and schemas.

mod batch;
mod cells;
mod defs;
mod table;

#[cfg(test)]
mod tests;

pub use batch::Batch;
pub use defs::{Def, DEFS};
