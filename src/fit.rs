//! `-- fit: logistic` models: the SELECT of a transform is the training set, the engine fits a logistic regression
//! on it and stores the coefficients instead of the SELECT's rows.
//!
//! Header:
//! ```sql
//! -- fit: logistic
//! -- target: win
//! -- keys: match_id, event_id
//! -- l2: 1.0
//! SELECT win, (hash(match_id) % 5 = 0)::INT AS holdout, * FROM wp_states ...
//! ```
//! One row per observation. `target` is a 0/1 column, an optional `holdout` column (0/1) keeps rows out of the fit
//! and scores the model on them, `keys` lists identifier columns that are not variables (never read, so they may be
//! text), `l2` is the ridge strength on standardized variables (default 1). Every other column is a numeric variable:
//! adding a column to the SELECT adds a variable, with no change to the code. Rows with a NULL or non-finite value are dropped.
//!
//! Output: table `<name>(feature, coefficient)` with an `intercept` row, and `<name>_quality(split, n, positives,
//! log_loss, brier, auc)` with a `train` row and, when there is a holdout, a `valid` row. Coefficients are on the
//! original scale of the variables: `p = 1 / (1 + exp(-(intercept + sum(coefficient * feature))))`.

use crate::metrics::parse_header;
use anyhow::{bail, Context, Result};
use arrow::array::{Array, Float64Array};
use duckdb::{params, Connection};

/// Default ridge penalty, on standardized variables (the intercept is not penalized). Small next to the thousands of rows.
const L2: f64 = 1.0;
const MAX_ITER: usize = 60;

#[derive(Debug, Clone, PartialEq)]
pub struct FitSpec {
    pub target: String,
    pub keys: Vec<String>,
    pub l2: f64,
    /// `-- max_rows: n`: fit on a deterministic sample of about n rows when the SELECT returns more.
    pub max_rows: Option<usize>,
    /// `-- refit_growth: 0.25`: keep the last fit until the SELECT has 25 % more rows than when it was fitted.
    pub refit_growth: Option<f64>,
}

/// `Some` when the model's header declares `-- fit: logistic`.
pub fn spec(sql: &str) -> Result<Option<FitSpec>> {
    let h = parse_header(sql);
    let Some(kind) = h.get("fit") else {
        return Ok(None);
    };
    if !kind.eq_ignore_ascii_case("logistic") {
        bail!("-- fit: {kind:?} is not supported (only logistic)");
    }
    let target = h
        .get("target")
        .filter(|t| !t.is_empty())
        .context("-- fit: logistic needs a -- target: <column>")?;
    let keys = h
        .get("keys")
        .map(|k| {
            k.split(',')
                .map(|c| c.trim().to_lowercase())
                .filter(|c| !c.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let l2 = match h.get("l2") {
        None => L2,
        Some(v) => v
            .parse::<f64>()
            .ok()
            .filter(|x| *x >= 0.0)
            .with_context(|| format!("-- l2: {v:?} is not a number >= 0"))?,
    };
    let max_rows = match h.get("max_rows") {
        None => None,
        Some(v) => Some(
            v.parse::<usize>()
                .ok()
                .filter(|&n| n >= 1000)
                .with_context(|| format!("-- max_rows: {v:?} is not a whole number >= 1000"))?,
        ),
    };
    let refit_growth = match h.get("refit_growth") {
        None => None,
        Some(v) => Some(
            v.parse::<f64>()
                .ok()
                .filter(|x| x.is_finite() && *x >= 0.0)
                .with_context(|| format!("-- refit_growth: {v:?} is not a number >= 0"))?,
        ),
    };
    Ok(Some(FitSpec {
        target: target.to_lowercase(),
        keys,
        l2,
        max_rows,
        refit_growth,
    }))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Logistic {
    pub intercept: f64,
    pub coefficients: Vec<f64>,
}

impl Logistic {
    pub fn predict(&self, row: &[f64]) -> f64 {
        let z = self.intercept
            + self
                .coefficients
                .iter()
                .zip(row)
                .map(|(b, x)| b * x)
                .sum::<f64>();
        sigmoid(z)
    }
}

fn sigmoid(z: f64) -> f64 {
    1.0 / (1.0 + (-z).exp())
}

/// Solves `a x = b` (n×n, row-major) by Gaussian elimination with partial pivoting.
fn solve(mut a: Vec<f64>, mut b: Vec<f64>, n: usize) -> Result<Vec<f64>> {
    for c in 0..n {
        let piv = (c..n)
            .max_by(|&i, &j| a[i * n + c].abs().total_cmp(&a[j * n + c].abs()))
            .unwrap();
        if a[piv * n + c].abs() < 1e-12 {
            bail!("singular system while fitting");
        }
        if piv != c {
            for k in 0..n {
                a.swap(c * n + k, piv * n + k);
            }
            b.swap(c, piv);
        }
        for r in c + 1..n {
            let f = a[r * n + c] / a[c * n + c];
            if f != 0.0 {
                for k in c..n {
                    a[r * n + k] -= f * a[c * n + k];
                }
                b[r] -= f * b[c];
            }
        }
    }
    let mut x = vec![0.0; n];
    for r in (0..n).rev() {
        let s: f64 = (r + 1..n).map(|k| a[r * n + k] * x[k]).sum();
        x[r] = (b[r] - s) / a[r * n + r];
    }
    Ok(x)
}

/// Rows are summed in `BLOCKS` fixed ranges, computed on every core and added in block order: the sums do not depend
/// on the number of threads, so a fit gives the same coefficients on any machine. (One thread over 3 million rows
/// was nearly all of `wp_model`'s 15 s.)
const BLOCKS: usize = 64;

/// `f` over `BLOCKS` consecutive ranges of `0..n`, in parallel, the results in range order.
fn by_blocks<T: Send>(n: usize, f: impl Fn(std::ops::Range<usize>) -> T + Sync) -> Result<Vec<T>> {
    let size = n.div_ceil(BLOCKS).max(1);
    let ranges: Vec<std::ops::Range<usize>> =
        (0..n).step_by(size).map(|a| a..(a + size).min(n)).collect();
    let workers = std::thread::available_parallelism()
        .map_or(1, |w| w.get())
        .min(ranges.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out: Vec<(usize, T)> = std::thread::scope(|s| -> Result<_> {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                s.spawn(|| {
                    let mut mine = vec![];
                    loop {
                        let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(r) = ranges.get(k) else { break };
                        mine.push((k, f(r.clone())));
                    }
                    mine
                })
            })
            .collect();
        let mut out = vec![];
        for h in handles {
            let mine = match h.join() {
                Ok(mine) => mine,
                Err(payload) => {
                    let msg = payload
                        .downcast_ref::<&str>()
                        .map(|s| (*s).to_string())
                        .or_else(|| payload.downcast_ref::<String>().cloned())
                        .unwrap_or_else(|| "unknown panic".into());
                    bail!("fit worker panicked: {msg}");
                }
            };
            out.extend(mine);
        }
        Ok(out)
    })?;
    out.sort_by_key(|(k, _)| *k);
    Ok(out.into_iter().map(|(_, v)| v).collect())
}

/// Penalized log-likelihood (to maximize) of `beta` on standardized rows `z` (n×(p+1), first column = 1).
fn objective(z: &[f64], y: &[f64], beta: &[f64], q: usize, lambda: f64) -> Result<f64> {
    let ll: f64 = by_blocks(y.len(), |rows| {
        let mut ll = 0.0;
        for i in rows {
            let eta: f64 = (0..q).map(|j| z[i * q + j] * beta[j]).sum();
            // log(1 + e^eta) computed stably
            let softplus = if eta > 0.0 {
                eta + (-eta).exp().ln_1p()
            } else {
                eta.exp().ln_1p()
            };
            ll += y[i] * eta - softplus;
        }
        ll
    })?
    .into_iter()
    .sum();
    Ok(ll - 0.5 * lambda * beta[1..].iter().map(|b| b * b).sum::<f64>())
}

/// Logistic regression by Newton's method (IRLS) with a ridge penalty. `x` is row-major, `n` rows × `p` variables.
/// Variables are standardized for the fit, coefficients are returned on the original scale.
/// A constant variable gets coefficient 0.
pub fn fit_logistic(x: &[f64], y: &[f64], p: usize, lambda: f64) -> Result<Logistic> {
    let n = y.len();
    if n == 0 {
        bail!("no rows to fit");
    }
    if x.len() != n * p {
        bail!(
            "input shape mismatch: {} values for {n} rows and {p} variables",
            x.len()
        );
    }
    if y.iter().any(|&v| v != 0.0 && v != 1.0) {
        bail!("the target must be 0 or 1");
    }
    let mut mean = vec![0.0; p];
    let mut sd = vec![0.0; p];
    for j in 0..p {
        let m = (0..n).map(|i| x[i * p + j]).sum::<f64>() / n as f64;
        let v = (0..n).map(|i| (x[i * p + j] - m).powi(2)).sum::<f64>() / n as f64;
        mean[j] = m;
        sd[j] = v.sqrt();
    }
    let q = p + 1;
    let mut z = vec![0.0; n * q];
    for i in 0..n {
        z[i * q] = 1.0;
        for j in 0..p {
            z[i * q + 1 + j] = if sd[j] > 1e-12 {
                (x[i * p + j] - mean[j]) / sd[j]
            } else {
                0.0
            };
        }
    }
    let mut beta = vec![0.0; q];
    let mut obj = objective(&z, y, &beta, q, lambda)?;
    for _ in 0..MAX_ITER {
        let parts = by_blocks(n, |rows| {
            let mut grad = vec![0.0; q];
            let mut hess = vec![0.0; q * q];
            for i in rows {
                let row = &z[i * q..(i + 1) * q];
                let eta: f64 = row.iter().zip(&beta).map(|(a, b)| a * b).sum();
                let pi = sigmoid(eta);
                let w = (pi * (1.0 - pi)).max(1e-9);
                for a in 0..q {
                    grad[a] += row[a] * (y[i] - pi);
                    for b in a..q {
                        hess[a * q + b] += w * row[a] * row[b];
                    }
                }
            }
            (grad, hess)
        })?;
        let mut grad = vec![0.0; q];
        let mut hess = vec![0.0; q * q];
        for (g, h) in &parts {
            grad.iter_mut().zip(g).for_each(|(a, b)| *a += b);
            hess.iter_mut().zip(h).for_each(|(a, b)| *a += b);
        }
        for a in 0..q {
            for b in 0..a {
                hess[a * q + b] = hess[b * q + a];
            }
        }
        for a in 1..q {
            grad[a] -= lambda * beta[a];
            hess[a * q + a] += lambda;
        }
        // Constant variables: pin to zero so the system stays solvable.
        for j in 0..p {
            if sd[j] <= 1e-12 {
                hess[(j + 1) * q + j + 1] += 1.0;
            }
        }
        hess[0] += 1e-9;
        let step = solve(hess, grad, q)?;
        // Step halving: never accept a worse penalized likelihood.
        let mut t = 1.0;
        let mut next = beta.clone();
        let mut next_obj = obj;
        for _ in 0..20 {
            next = beta.iter().zip(&step).map(|(b, d)| b + t * d).collect();
            next_obj = objective(&z, y, &next, q, lambda)?;
            if next_obj >= obj - 1e-12 {
                break;
            }
            t /= 2.0;
        }
        let delta = next
            .iter()
            .zip(&beta)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        beta = next;
        let gain = next_obj - obj;
        obj = next_obj;
        if delta < 1e-8 || gain.abs() < 1e-10 {
            break;
        }
    }
    let mut coefficients = vec![0.0; p];
    let mut intercept = beta[0];
    for j in 0..p {
        if sd[j] > 1e-12 {
            coefficients[j] = beta[j + 1] / sd[j];
            intercept -= coefficients[j] * mean[j];
        }
    }
    Ok(Logistic {
        intercept,
        coefficients,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Quality {
    pub n: usize,
    pub positives: usize,
    pub log_loss: f64,
    pub brier: f64,
    pub auc: f64,
}

/// Area under the ROC curve (rank statistic, ties share their average rank). NaN when a class is missing.
pub fn auc(scores: &[f64], y: &[f64]) -> f64 {
    let mut idx: Vec<usize> = (0..scores.len()).collect();
    idx.sort_by(|&a, &b| scores[a].total_cmp(&scores[b]));
    let (mut rank_sum, mut pos) = (0.0, 0.0);
    let mut i = 0;
    while i < idx.len() {
        let mut j = i;
        while j + 1 < idx.len() && scores[idx[j + 1]] == scores[idx[i]] {
            j += 1;
        }
        let avg_rank = (i + j) as f64 / 2.0 + 1.0;
        for &k in &idx[i..=j] {
            if y[k] == 1.0 {
                rank_sum += avg_rank;
                pos += 1.0;
            }
        }
        i = j + 1;
    }
    let neg = y.len() as f64 - pos;
    if pos == 0.0 || neg == 0.0 {
        return f64::NAN;
    }
    (rank_sum - pos * (pos + 1.0) / 2.0) / (pos * neg)
}

pub fn quality(model: &Logistic, x: &[f64], y: &[f64], p: usize) -> Quality {
    let n = y.len();
    let scores: Vec<f64> = (0..n)
        .map(|i| model.predict(&x[i * p..(i + 1) * p]))
        .collect();
    let eps = 1e-15;
    let log_loss = scores
        .iter()
        .zip(y)
        .map(|(&s, &t)| {
            let s = s.clamp(eps, 1.0 - eps);
            -(t * s.ln() + (1.0 - t) * (1.0 - s).ln())
        })
        .sum::<f64>()
        / n as f64;
    let brier = scores
        .iter()
        .zip(y)
        .map(|(s, t)| (s - t).powi(2))
        .sum::<f64>()
        / n as f64;
    Quality {
        n,
        positives: y.iter().filter(|&&t| t == 1.0).count(),
        log_loss,
        brier,
        auc: auc(&scores, y),
    }
}

fn ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// Rows the model's SELECT returns.
pub fn count_rows(conn: &Connection, sql: &str) -> Result<i64> {
    Ok(
        conn.query_row(&format!("SELECT count(*) FROM (\n{sql}\n)"), [], |r| {
            r.get(0)
        })?,
    )
}

/// Whole groups of rows (the matches of `match_key`) for a fit on a sample: the tables keyed by that column the SELECT
/// reads (directly or through views) are masked, by a temporary view of the same name, to the keys whose hash falls
/// under a threshold. Only those games are computed: a sample of rows still computed the whole training set, twice
/// (once to count it), 300 s at 1,000,000 games for `wp_model`.
pub struct GroupSample {
    pub key: String,
    /// Name of the main database, where the masked tables are.
    pub db: String,
    /// The masked tables, and whether they carry `_arrival` (hidden from the models).
    pub tables: Vec<(String, bool)>,
    /// Distinct keys in the data.
    pub groups: i64,
}

/// Games of the pilot that measures the rows of the SELECT per game.
const PILOT_GROUPS: f64 = 5000.0;

impl GroupSample {
    /// Masks the tables to the keys whose hash is under `per_million` (in millionths), or shows them whole.
    fn mask(&self, conn: &Connection, per_million: Option<i64>) -> Result<()> {
        let db = self.db.replace('"', "\"\"");
        for (name, arrival) in &self.tables {
            let cols = if *arrival {
                "* EXCLUDE (_arrival)"
            } else {
                "*"
            };
            let sql = match per_million {
                Some(t) => format!(
                    "CREATE OR REPLACE TEMP VIEW {name} AS SELECT {cols} FROM \"{db}\".main.{name} WHERE hash({}) % 1000000 < {t}",
                    ident(&self.key)
                ),
                None if *arrival => format!(
                    "CREATE OR REPLACE TEMP VIEW {name} AS SELECT {cols} FROM \"{db}\".main.{name}"
                ),
                None => format!("DROP VIEW IF EXISTS temp.main.{name}"),
            };
            conn.execute_batch(&sql)?;
        }
        Ok(())
    }

    /// The rows of the SELECT on whole groups, about `max` of them when it has more: a pilot of `PILOT_GROUPS` groups
    /// gives the rows per group. Returns the rows of the whole SELECT (estimated when sampled) and whether it was.
    fn fill(&self, conn: &Connection, sql: &str, tmp: &str, max: usize) -> Result<(i64, bool)> {
        let res = (|| -> Result<(i64, bool)> {
            let pilot = (PILOT_GROUPS / self.groups.max(1) as f64 * 1e6).ceil() as i64;
            let total = if pilot >= 1_000_000 {
                count_rows(conn, sql)?
            } else {
                self.mask(conn, Some(pilot))?;
                let rows = count_rows(conn, sql)?;
                (rows as f64 * 1e6 / pilot as f64).round() as i64
            };
            let share = (max as f64 / total.max(1) as f64 * 1e6) as i64;
            if share >= 1_000_000 {
                self.mask(conn, None)?;
                conn.execute_batch(&format!("CREATE OR REPLACE TEMP TABLE {tmp} AS\n{sql}"))?;
                return Ok((total, false));
            }
            self.mask(conn, Some(share))?;
            conn.execute_batch(&format!("CREATE OR REPLACE TEMP TABLE {tmp} AS\n{sql}"))?;
            Ok((total, true))
        })();
        self.mask(conn, None)?;
        res
    }
}

/// Runs the model's SELECT, fits, and writes `<name>` and `<name>_quality`. Returns the rows of the SELECT.
/// With `max_rows` and a `GroupSample`, the sample is made of whole groups, and only those are computed.
pub fn run(
    conn: &Connection,
    name: &str,
    sql: &str,
    spec: &FitSpec,
    groups: Option<&GroupSample>,
) -> Result<i64> {
    let t = std::time::Instant::now();
    let tmp = format!("_fit_data_{name}");
    if let (Some(max), Some(g)) = (spec.max_rows, groups) {
        let (total, sampled) = g.fill(conn, sql, &tmp, max)?;
        if sampled {
            let n: i64 =
                conn.query_row(&format!("SELECT count(*) FROM {tmp}"), [], |r| r.get(0))?;
            println!(
                "  {name}: fitted on {n} rows of whole groups of {}, of about {total}",
                g.key
            );
        }
        crate::transform::mark(&format!("{name}: sample computed"));
        let result = run_on(conn, name, &tmp, spec, t);
        conn.execute_batch(&format!("DROP TABLE IF EXISTS {tmp}"))?;
        return result.map(|_| total);
    }
    let total = count_rows(conn, sql)?;
    let sampled = spec.max_rows.filter(|&m| total > m as i64);
    match sampled {
        // The same rows are kept on every run: the sample depends on the content of the rows, not on their order.
        Some(max) => {
            let threshold = (max as f64 / total as f64 * 1e6) as i64;
            let row = if spec.keys.is_empty() {
                "t".to_string()
            } else {
                spec.keys
                    .iter()
                    .map(|k| ident(k))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            conn.execute_batch(&format!(
                "CREATE OR REPLACE TEMP TABLE {tmp} AS SELECT * FROM (\n{sql}\n) t WHERE hash({row}) % 1000000 < {threshold}"
            ))?;
            println!("  {name}: fitted on a sample of about {max} of {total} rows");
        }
        None => conn.execute_batch(&format!("CREATE OR REPLACE TEMP TABLE {tmp} AS\n{sql}"))?,
    }
    let result = run_on(conn, name, &tmp, spec, t);
    conn.execute_batch(&format!("DROP TABLE IF EXISTS {tmp}"))?;
    result.map(|_| total)
}

fn run_on(
    conn: &Connection,
    name: &str,
    tmp: &str,
    spec: &FitSpec,
    t0: std::time::Instant,
) -> Result<()> {
    let mut st = conn.prepare(&format!("SELECT column_name FROM (DESCRIBE {tmp})"))?;
    let cols: Vec<String> = st
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<_, _>>()?;
    if !cols.iter().any(|c| c.eq_ignore_ascii_case(&spec.target)) {
        bail!(
            "target column {:?} is not in the SELECT ({cols:?})",
            spec.target
        );
    }
    let holdout = cols.iter().position(|c| c.eq_ignore_ascii_case("holdout"));
    let target = cols
        .iter()
        .position(|c| c.eq_ignore_ascii_case(&spec.target))
        .unwrap();
    let features: Vec<usize> = (0..cols.len())
        .filter(|&i| {
            i != target
                && Some(i) != holdout
                && !spec.keys.iter().any(|k| k.eq_ignore_ascii_case(&cols[i]))
        })
        .collect();
    if features.is_empty() {
        bail!("no variable column to fit");
    }
    // Only the target, the holdout flag and the variables are read: keys may be text.
    let used: Vec<usize> = std::iter::once(target)
        .chain(holdout)
        .chain(features.iter().copied())
        .collect();
    let select = used
        .iter()
        .map(|&i| format!("CAST({} AS DOUBLE)", ident(&cols[i])))
        .collect::<Vec<_>>()
        .join(", ");
    // The rows read and their standardized copy live outside DuckDB: its limit is lowered by their size while they
    // exist, so the pass stays within `memory_limit` (4 million rows of `wp_model` took 1.3 GB on top of DuckDB's 4 GB
    // at 1,000,000 games, and the container was stopped).
    let rows: i64 = conn.query_row(&format!("SELECT count(*) FROM {tmp}"), [], |r| r.get(0))?;
    let rows = rows.max(0) as u64;
    let _limit = LowerLimit::new(conn, rows * (2 * used.len() as u64 + 1) * 8)?;
    let mut st = conn.prepare(&format!("SELECT {select} FROM {tmp}"))?;
    let p = features.len();
    let (mut xt, mut yt, mut xv, mut yv) = (
        Vec::with_capacity(rows as usize * p),
        Vec::with_capacity(rows as usize),
        vec![],
        vec![],
    );
    let mut dropped = 0usize;
    // Read as Arrow batches: one call per value of four million rows cost more than the fit itself.
    let off = if holdout.is_some() { 2 } else { 1 };
    for batch in st.query_arrow([])? {
        let cols: Vec<&Float64Array> = (0..used.len())
            .map(|i| {
                batch
                    .column(i)
                    .as_any()
                    .downcast_ref::<Float64Array>()
                    .context("a fit column is not DOUBLE")
            })
            .collect::<Result<_>>()?;
        let mut v = vec![0.0; used.len()];
        'row: for r in 0..batch.num_rows() {
            for (j, c) in cols.iter().enumerate() {
                if c.is_null(r) || !c.value(r).is_finite() {
                    dropped += 1;
                    continue 'row;
                }
                v[j] = c.value(r);
            }
            let (xs, ys) = if holdout.is_some() && v[1] != 0.0 {
                (&mut xv, &mut yv)
            } else {
                (&mut xt, &mut yt)
            };
            xs.extend_from_slice(&v[off..]);
            ys.push(v[0]);
        }
    }
    crate::transform::mark(&format!("{name}: rows read"));
    // No rows (an empty lab): write empty tables, the models that apply the coefficients then read nothing.
    let fitted = if yt.is_empty() {
        None
    } else {
        Some(fit_logistic(&xt, &yt, p, spec.l2).with_context(|| format!("fitting {name}"))?)
    };
    crate::transform::mark(&format!("{name}: fitted"));
    let mut qualities = vec![];
    if let Some(model) = &fitted {
        qualities.push(("train", quality(model, &xt, &yt, p)));
        if !yv.is_empty() {
            qualities.push(("valid", quality(model, &xv, &yv, p)));
        }
    }
    conn.execute_batch(&format!(
        "CREATE OR REPLACE TABLE {name}(feature VARCHAR, coefficient DOUBLE);
         CREATE OR REPLACE TABLE {name}_quality(split VARCHAR, n BIGINT, positives BIGINT, log_loss DOUBLE, brier DOUBLE, auc DOUBLE);"
    ))?;
    let mut ins = conn.prepare(&format!("INSERT INTO {name} VALUES (?, ?)"))?;
    if let Some(model) = &fitted {
        ins.execute(params!["intercept", model.intercept])?;
        for (&i, c) in features.iter().zip(&model.coefficients) {
            ins.execute(params![cols[i], c])?;
        }
    }
    let mut insq = conn.prepare(&format!(
        "INSERT INTO {name}_quality VALUES (?, ?, ?, ?, ?, ?)"
    ))?;
    for (split, q) in &qualities {
        let auc = if q.auc.is_nan() { None } else { Some(q.auc) };
        insq.execute(params![
            split,
            q.n as i64,
            q.positives as i64,
            q.log_loss,
            q.brier,
            auc
        ])?;
    }
    if dropped > 0 {
        eprintln!("  {name}: {dropped} rows with NULL dropped");
    }
    for (split, q) in &qualities {
        println!(
            "  {name} [{split}]: n={} log_loss={:.4} brier={:.4} auc={:.4} (fit {:.1?})",
            q.n,
            q.log_loss,
            q.brier,
            q.auc,
            t0.elapsed()
        );
    }
    Ok(())
}

/// DuckDB's memory limit lowered by `bytes` (to a quarter of it at most) until dropped, then set back to the limit of
/// the pass (`pw_memory_limit`, as configured: DuckDB prints its own rounded).
struct LowerLimit<'a> {
    conn: &'a Connection,
    before: String,
}

impl<'a> LowerLimit<'a> {
    fn new(conn: &'a Connection, bytes: u64) -> Result<Self> {
        let before: String = conn.query_row(
            "SELECT coalesce(CAST(getvariable('pw_memory_limit') AS VARCHAR), current_setting('memory_limit'))",
            [],
            |r| r.get(0),
        )?;
        if let Some(limit) = parse_size(&before) {
            let lowered = limit.saturating_sub(bytes).max(limit / 4);
            // Above what DuckDB holds pinned, it keeps its limit: the fit then runs over budget rather than failing.
            if let Err(e) = conn.execute_batch(&format!(
                "SET memory_limit = '{}MB'",
                (lowered / 1_000_000).max(1)
            )) {
                eprintln!("  memory limit kept at {before} during the fit: {e}");
            }
        }
        Ok(LowerLimit { conn, before })
    }
}

impl Drop for LowerLimit<'_> {
    fn drop(&mut self) {
        let _ = self.conn.execute_batch(&format!(
            "SET memory_limit = '{}'",
            self.before.replace('\'', "''")
        ));
    }
}

/// Bytes of a size as DuckDB prints it (`3.7 GiB`, `500.0 MiB`, `4.0 GB`).
fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim();
    let split = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(s.len());
    let value: f64 = s[..split].trim().parse().ok()?;
    let unit = match s[split..].trim().to_ascii_lowercase().as_str() {
        "" | "b" | "bytes" => 1.0,
        "kb" => 1e3,
        "mb" => 1e6,
        "gb" => 1e9,
        "tb" => 1e12,
        "kib" => 1024.0,
        "mib" => 1024f64.powi(2),
        "gib" => 1024f64.powi(3),
        "tib" => 1024f64.powi(4),
        _ => return None,
    };
    Some((value * unit) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowers_the_memory_limit_while_the_rows_are_read() {
        assert_eq!(parse_size("3.7 GiB"), Some((3.7 * 1024f64.powi(3)) as u64));
        assert_eq!(parse_size("500.0 MiB"), Some(500 * 1024 * 1024));
        assert_eq!(parse_size("4GB"), Some(4_000_000_000));
        assert_eq!(parse_size("lots"), None);
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("SET memory_limit = '4GB'; SET VARIABLE pw_memory_limit = '4GB'")
            .unwrap();
        let limit = |c: &Connection| -> u64 {
            parse_size(
                &c.query_row("SELECT current_setting('memory_limit')", [], |r| {
                    r.get::<_, String>(0)
                })
                .unwrap(),
            )
            .unwrap()
        };
        let before = limit(&conn);
        {
            let _l = LowerLimit::new(&conn, 1_000_000_000).unwrap();
            assert!(limit(&conn) < before - 900_000_000);
        }
        assert_eq!(limit(&conn), before);
    }

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    fn synthetic(n: usize, seed: u64) -> (Vec<f64>, Vec<f64>) {
        let mut rng = Lcg(seed);
        let (mut x, mut y) = (vec![], vec![]);
        for _ in 0..n {
            let a = rng.next() * 4.0 - 2.0;
            let b = rng.next() * 10.0;
            x.extend([a, b]);
            let pr = sigmoid(-0.5 + 1.5 * a - 0.3 * b);
            y.push(if rng.next() < pr { 1.0 } else { 0.0 });
        }
        (x, y)
    }

    #[test]
    fn recovers_coefficients() {
        let (x, y) = synthetic(40_000, 7);
        let m = fit_logistic(&x, &y, 2, L2).unwrap();
        assert!((m.intercept + 0.5).abs() < 0.1, "{m:?}");
        assert!((m.coefficients[0] - 1.5).abs() < 0.1, "{m:?}");
        assert!((m.coefficients[1] + 0.3).abs() < 0.03, "{m:?}");
        let q = quality(&m, &x, &y, 2);
        assert!(q.auc > 0.8 && q.log_loss < 0.5, "{q:?}");
    }

    #[test]
    fn separable_data_stays_finite() {
        let x: Vec<f64> = (0..200).map(|i| i as f64 - 100.0).collect();
        let y: Vec<f64> = x.iter().map(|&v| if v > 0.0 { 1.0 } else { 0.0 }).collect();
        let m = fit_logistic(&x, &y, 1, L2).unwrap();
        assert!(m.coefficients[0].is_finite() && m.coefficients[0] > 0.0);
    }

    #[test]
    fn constant_column_gets_zero() {
        let (mut x, y) = synthetic(2_000, 3);
        for i in 0..y.len() {
            x[i * 2 + 1] = 5.0;
        }
        let m = fit_logistic(&x, &y, 2, L2).unwrap();
        assert_eq!(m.coefficients[1], 0.0);
        assert!(m.coefficients[0] > 0.5);
    }

    #[test]
    fn auc_and_ties() {
        assert_eq!(auc(&[0.1, 0.4, 0.35, 0.8], &[0.0, 0.0, 1.0, 1.0]), 0.75);
        assert_eq!(auc(&[0.5, 0.5], &[0.0, 1.0]), 0.5);
        assert!(auc(&[0.5, 0.6], &[1.0, 1.0]).is_nan());
    }

    #[test]
    fn reads_spec() {
        assert_eq!(spec("SELECT 1").unwrap(), None);
        let s = spec("-- fit: logistic\n-- target: Win\nSELECT 1")
            .unwrap()
            .unwrap();
        assert_eq!(s.target, "win");
        let s = spec("-- fit: logistic\n-- target: y\n-- keys: A, b\n-- l2: 0.5\nSELECT 1")
            .unwrap()
            .unwrap();
        assert_eq!(
            (s.keys, s.l2),
            (vec!["a".to_string(), "b".to_string()], 0.5)
        );
        assert!(spec("-- fit: logistic\nSELECT 1").is_err());
        assert!(spec("-- fit: forest\n-- target: y\nSELECT 1").is_err());
    }

    #[test]
    fn fits_a_sql_model_with_holdout() {
        let conn = Connection::open_in_memory().unwrap();
        let (x, y) = synthetic(20_000, 11);
        conn.execute_batch("CREATE TABLE obs(id INT, a DOUBLE, b DOUBLE, y INT)")
            .unwrap();
        let mut ins = conn.prepare("INSERT INTO obs VALUES (?, ?, ?, ?)").unwrap();
        for i in 0..y.len() {
            ins.execute(params![i as i64, x[2 * i], x[2 * i + 1], y[i] as i64])
                .unwrap();
        }
        let sql = "-- fit: logistic\n-- target: y\n-- keys: id, tag\nSELECT y, (id % 5 = 0)::INT AS holdout, id, 'x' AS tag, a, b FROM obs";
        let s = spec(sql).unwrap().unwrap();
        run(&conn, "m", sql, &s, None).unwrap();
        let a: f64 = conn
            .query_row("SELECT coefficient FROM m WHERE feature = 'a'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!((a - 1.5).abs() < 0.15, "{a}");
        let (n, auc): (i64, f64) = conn
            .query_row(
                "SELECT n, auc FROM m_quality WHERE split = 'valid'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(n, 4000);
        assert!(auc > 0.8);
    }

    #[test]
    fn samples_whole_groups() {
        let conn = Connection::open_in_memory().unwrap();
        // 10,000 groups of 2 rows: the pilot reads half of them, the sample about 5,000 rows.
        conn.execute_batch(
            "CREATE TABLE obs AS SELECT i // 2 AS grp, i, (i % 3 = 0)::INT AS y, (i % 7)::DOUBLE AS a FROM range(20000) t(i)",
        )
        .unwrap();
        let g = GroupSample {
            key: "grp".into(),
            db: "memory".into(),
            tables: vec![("obs".into(), false)],
            groups: 10_000,
        };
        let (total, sampled) = g
            .fill(&conn, "SELECT grp, y, a FROM obs", "_t", 5000)
            .unwrap();
        assert!(sampled);
        assert!((total - 20_000).abs() < 1000, "{total}");
        let (rows, broken): (i64, i64) = conn
            .query_row(
                "SELECT count(*), (SELECT count(*) FROM (SELECT grp FROM _t GROUP BY grp HAVING count(*) <> 2)) FROM _t",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert!((4000..6000).contains(&rows), "{rows}");
        assert_eq!(broken, 0);
        // The same sample every time, and the table shows all its rows again.
        g.fill(&conn, "SELECT grp, y, a FROM obs", "_u", 5000)
            .unwrap();
        let same: i64 = conn
            .query_row(
                "SELECT count(*) FROM (SELECT * FROM _t EXCEPT ALL SELECT * FROM _u)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(same, 0);
        let all: i64 = conn
            .query_row("SELECT count(*) FROM obs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(all, 20_000);
    }
}
