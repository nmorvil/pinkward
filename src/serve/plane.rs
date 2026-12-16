//! The player plane: binary, columnar answers for the whole roster of a period.
use super::catalog::{built, catalog, has_table, period};
use super::http::{span, BadRequest};
use anyhow::{Context, Result};
use duckdb::arrow::array::{Array, StringArray, UInt16Array, UInt32Array, UInt8Array};
use duckdb::{params, params_from_iter, Connection};
use serde::Deserialize;
use std::time::Instant;

#[derive(Debug, Default, Deserialize)]
pub struct PlaneMetricQuery {
    pub(super) period: Option<String>,
    pub(super) metric: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct PlaneRowsQuery {
    pub(super) period: Option<String>,
    pub(super) puuids: Option<String>,
}

/// The most puuids `plane_rows` takes: a watchlist, not a dump of the table.
const PUUIDS_MAX: usize = 500;

const PWP1: &[u8; 4] = b"PWP1";
const PWM1: &[u8; 4] = b"PWM1";
const PWN1: &[u8; 4] = b"PWN1";

/// `GET /api/plane`: the roster of a period, sorted by player id.
pub fn plane_roster(conn: &Connection, requested_period: Option<&str>) -> Result<Vec<u8>> {
    let per = period(conn, requested_period)?;
    let mut ids: Vec<u32> = Vec::with_capacity(2048);
    let mut lps: Vec<u16> = Vec::with_capacity(2048);
    let mut games: Vec<u16> = Vec::with_capacity(2048);
    let mut roles: Vec<u8> = Vec::with_capacity(2048);
    let mut tiers: Vec<u8> = Vec::with_capacity(2048);
    let mut flags: Vec<u8> = Vec::with_capacity(2048);
    if built(conn)? && has_table(conn, "player_list")? {
        let sql = "WITH r AS (
                 SELECT player_id,
                     CASE upper(coalesce(main_role, ''))
                         WHEN 'TOP' THEN 0 WHEN 'JUNGLE' THEN 1 WHEN 'MIDDLE' THEN 2
                         WHEN 'BOTTOM' THEN 3 WHEN 'UTILITY' THEN 4 ELSE 255 END AS role,
                     CASE upper(coalesce(tier, ''))
                         WHEN 'IRON' THEN 0 WHEN 'BRONZE' THEN 1 WHEN 'SILVER' THEN 2 WHEN 'GOLD' THEN 3
                         WHEN 'PLATINUM' THEN 4 WHEN 'EMERALD' THEN 5 WHEN 'DIAMOND' THEN 6
                         WHEN 'MASTER' THEN 7 WHEN 'GRANDMASTER' THEN 8 WHEN 'CHALLENGER' THEN 9
                         ELSE 255 END AS tier,
                     coalesce(league_points, 0) AS lp,
                     coalesce(games, 0) AS games,
                     coalesce(tracked, false) AS tracked
                 FROM player_list
                 WHERE period_days = ?
             )
             SELECT CAST(row_number() OVER (ORDER BY player_id) AS UINTEGER) AS id,
                 CAST(CASE WHEN tier = 255 THEN 0 ELSE least(greatest(lp, 0), 65535) END AS USMALLINT) AS lp,
                 CAST(least(greatest(games, 0), 65535) AS USMALLINT) AS games,
                 CAST(role AS UTINYINT) AS role,
                 CAST(tier AS UTINYINT) AS tier,
                 CAST(tracked AS UTINYINT) AS flags
             FROM r ORDER BY player_id";
        let t = Instant::now();
        let mut stmt = conn.prepare(sql)?;
        for batch in stmt.query_arrow(params![per.days as i64])? {
            let ids_col = batch
                .column(0)
                .as_any()
                .downcast_ref::<UInt32Array>()
                .context("player_id is not UINTEGER")?;
            let lps_col = batch
                .column(1)
                .as_any()
                .downcast_ref::<UInt16Array>()
                .context("lp is not USMALLINT")?;
            let games_col = batch
                .column(2)
                .as_any()
                .downcast_ref::<UInt16Array>()
                .context("games is not USMALLINT")?;
            let roles_col = batch
                .column(3)
                .as_any()
                .downcast_ref::<UInt8Array>()
                .context("role is not UTINYINT")?;
            let tiers_col = batch
                .column(4)
                .as_any()
                .downcast_ref::<UInt8Array>()
                .context("tier is not UTINYINT")?;
            let flags_col = batch
                .column(5)
                .as_any()
                .downcast_ref::<UInt8Array>()
                .context("flags is not UTINYINT")?;
            for i in 0..batch.num_rows() {
                ids.push(ids_col.value(i));
                lps.push(lps_col.value(i));
                games.push(games_col.value(i));
                roles.push(roles_col.value(i));
                tiers.push(tiers_col.value(i));
                flags.push(flags_col.value(i));
            }
        }
        span("player_list", t);
    }
    let n = ids.len() as u32;
    let mut out = Vec::with_capacity(16 + ids.len() * 11);
    out.extend_from_slice(PWP1);
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&per.days.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for v in &ids {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for v in &lps {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for v in &games {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&roles);
    out.extend_from_slice(&tiers);
    out.extend_from_slice(&flags);
    Ok(out)
}

/// `GET /api/plane/metric`: one metric's percentiles in tenths of a point for the roster's row order.
/// `None` when the metric is unknown.
pub fn plane_metric(
    conn: &Connection,
    requested_period: Option<&str>,
    metric: &str,
) -> Result<Option<Vec<u8>>> {
    let per = period(conn, requested_period)?;
    let cat = catalog(conn)?;
    let Some(pos) = cat
        .metrics
        .iter()
        .position(|(name, _)| name == metric)
        .map(|i| i + 1)
    else {
        return Ok(None);
    };
    let mut values: Vec<u16> = Vec::with_capacity(2048);
    if built(conn)? && has_table(conn, "player_list")? {
        let sql = format!(
            "SELECT CAST(CASE WHEN tenths IS NULL OR tenths[{pos}] IS NULL THEN 65535
                         ELSE least(greatest(tenths[{pos}]::INTEGER, 0), 1000) END AS USMALLINT) AS tenths
             FROM player_list WHERE period_days = ?
             ORDER BY player_id"
        );
        let t = Instant::now();
        let mut stmt = conn.prepare(&sql)?;
        for batch in stmt.query_arrow(params![per.days as i64])? {
            let col = batch
                .column(0)
                .as_any()
                .downcast_ref::<UInt16Array>()
                .context("tenths is not USMALLINT")?;
            for i in 0..batch.num_rows() {
                values.push(col.value(i));
            }
        }
        span("player_list", t);
    }
    let n = values.len() as u32;
    let mut out = Vec::with_capacity(16 + values.len() * 2);
    out.extend_from_slice(PWM1);
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&per.days.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for v in &values {
        out.extend_from_slice(&v.to_le_bytes());
    }
    Ok(Some(out))
}

/// `GET /api/plane/names`: the Riot IDs of the roster, as a UTF-8 blob with a table of offsets.
pub fn plane_names(conn: &Connection, requested_period: Option<&str>) -> Result<Vec<u8>> {
    let per = period(conn, requested_period)?;
    let mut offsets: Vec<u32> = Vec::with_capacity(2049);
    offsets.push(0);
    let mut blob: Vec<u8> = Vec::new();
    if built(conn)? && has_table(conn, "player_list")? {
        let sql = "SELECT coalesce(riot_id, '') AS riot_id
             FROM player_list WHERE period_days = ?
             ORDER BY player_id";
        let t = Instant::now();
        let mut stmt = conn.prepare(sql)?;
        for batch in stmt.query_arrow(params![per.days as i64])? {
            let col = batch
                .column(0)
                .as_any()
                .downcast_ref::<StringArray>()
                .context("riot_id is not VARCHAR")?;
            for i in 0..batch.num_rows() {
                blob.extend_from_slice(col.value(i).as_bytes());
                offsets.push(blob.len() as u32);
            }
        }
        span("player_list", t);
    }
    let n = (offsets.len() - 1) as u32;
    let bytes = blob.len() as u32;
    let mut out = Vec::with_capacity(16 + offsets.len() * 4 + blob.len());
    out.extend_from_slice(PWN1);
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&per.days.to_le_bytes());
    out.extend_from_slice(&bytes.to_le_bytes());
    for off in &offsets {
        out.extend_from_slice(&off.to_le_bytes());
    }
    out.extend_from_slice(&blob);
    Ok(out)
}

/// `GET /api/plane/puuid/{row}?period=`: the PUUID of the roster's row `row` (1-based, the roster's `player_id`
/// column), to open their sheet. The internal player ids are 63-bit hashes: the roster numbers its rows instead.
pub fn plane_puuid(
    conn: &Connection,
    requested_period: Option<&str>,
    row: &str,
) -> Result<Option<String>> {
    let Some(row) = row.parse::<u32>().ok().filter(|r| *r > 0) else {
        return Ok(None);
    };
    if !built(conn)? || !has_table(conn, "player_list")? {
        return Ok(None);
    }
    let per = period(conn, requested_period)?;
    let t = Instant::now();
    let mut stmt = conn.prepare(
        "SELECT puuid FROM player_list WHERE period_days = ? ORDER BY player_id LIMIT 1 OFFSET ?",
    )?;
    let mut rows = stmt.query(params![per.days as i64, i64::from(row) - 1])?;
    let puuid = match rows.next()? {
        Some(r) => Some(r.get::<_, String>(0)?),
        None => None,
    };
    span("player_list", t);
    Ok(puuid)
}

/// `GET /api/plane/rows`: the 1-based roster rows of the given puuids, in roster order, unknown puuids left out.
pub fn plane_rows(
    conn: &Connection,
    requested_period: Option<&str>,
    puuids: &str,
) -> Result<Vec<u32>> {
    let ids: Vec<&str> = puuids
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if ids.len() > PUUIDS_MAX {
        return Err(BadRequest(format!("puuids takes at most {PUUIDS_MAX} puuids")).into());
    }
    let per = period(conn, requested_period)?;
    if ids.is_empty() || !built(conn)? || !has_table(conn, "player_list")? {
        return Ok(Vec::new());
    }
    let list = (0..ids.len())
        .map(|_| "pw_player_id(?)")
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "WITH r AS (
             SELECT player_id, CAST(row_number() OVER (ORDER BY player_id) AS UINTEGER) AS n
             FROM player_list WHERE period_days = {}
         )
         SELECT n FROM r WHERE player_id IN ({list}) ORDER BY player_id",
        per.days
    );
    let args: Vec<String> = ids.iter().map(|s| (*s).to_string()).collect();
    let t = Instant::now();
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(params_from_iter(args.iter()), |row| row.get::<_, u32>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    span("player_list", t);
    Ok(rows)
}
