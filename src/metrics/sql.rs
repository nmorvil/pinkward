//! SQL fragments and small query helpers shared by the metrics stages: periods, score, percentile,
//! wrapping of a metric SELECT and literal escaping.

use anyhow::{bail, Context, Result};
use duckdb::Connection;

use super::model::Metric;
use crate::transform::strip_sql;

pub(super) fn lit(s: &str) -> String {
    s.replace('\'', "''")
}

pub(super) fn count(conn: &Connection, table: &str) -> Result<i64> {
    Ok(conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?)
}

/// Wraps a metric's SELECT, dropping rows without a value.
pub(super) fn wrap(m: &Metric, cols: &str) -> String {
    let sql = strip_sql(&m.sql, false);
    let sql = sql.trim().trim_end_matches(';');
    format!(
        "SELECT '{}' AS metric, {cols} FROM (\n{sql}\n) WHERE value IS NOT NULL",
        lit(&m.name)
    )
}

pub const DEFAULT_PERIODS: [u32; 3] = [7, 14, 30];

/// `[params] periods_days = "7,14,30"` (or a single number): windows in days, relative to now.
/// The longest one has no lower bound: it covers the whole collected history.
pub(super) fn periods(conn: &Connection) -> Result<Vec<u32>> {
    let raw: Option<String> = conn.query_row(
        "SELECT CAST(getvariable('periods_days') AS VARCHAR)",
        [],
        |r| r.get(0),
    )?;
    let Some(raw) = raw else {
        return Ok(DEFAULT_PERIODS.to_vec());
    };
    let mut out = Vec::new();
    for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let d: u32 = part
            .parse()
            .ok()
            .filter(|d| *d > 0)
            .with_context(|| format!("periods_days: {part:?} is not a number of days"))?;
        out.push(d);
    }
    if out.is_empty() {
        bail!("periods_days is empty");
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// SQL condition keeping the rows of `col` (a naive UTC timestamp) inside the period.
pub fn since(col: &str, days: u32, longest: u32) -> String {
    if days >= longest {
        "TRUE".into()
    } else {
        format!("{col} >= {NOW} - INTERVAL '{days} days'")
    }
}

/// The moment the periods end: the one the metrics stage set for the whole pass (`pw_now`, epoch µs), so that the
/// metrics and the ratings, computed in two transactions, agree on it; the current time elsewhere (the API).
pub const NOW: &str =
    "make_timestamp(coalesce(getvariable('pw_now'), epoch_us(get_current_timestamp())))";

/// The score an average is ranked by: oriented by `direction` (higher is better), and rounded to 9 decimals. The last
/// bits of an average depend on the order its values were summed in (threads, the order rows were written), so that
/// two players with the same average could be tied in one pass and not in the next, and a percentile move by points
/// between two passes over the same games: the rounding keeps equal averages tied.
pub fn score_sql(direction: &str, avg: &str) -> String {
    format!("round(CASE {direction} WHEN 'lower' THEN -({avg}) ELSE {avg} END, 9)")
}

/// Percentile of a score in a `metric_reference` row found by an ASOF join (`r`): the share of the
/// reference below the score, plus half of the ties.
pub const PERCENTILE_SQL: &str = "CASE WHEN r.total > 0 AND isfinite(a.score)
    THEN round(100 * (CASE WHEN r.score = a.score THEN r.below + 0.5 * r.equal ELSE r.below + r.equal END) / r.total, 1) END";
