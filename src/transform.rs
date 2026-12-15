use crate::{
    config::Config,
    db::Db,
    flatten::{Def, DEFS},
    keys, metrics, ratings,
};
use anyhow::{bail, Context, Result};
use duckdb::Connection;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// `PINKWARD_TRACE=1`: prints `[trace] +<ms> <what>`, the time since the process started, at the steps of a pass.
pub(crate) fn mark(what: &str) {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let start = *START.get_or_init(Instant::now);
    if std::env::var_os("PINKWARD_TRACE").is_some() {
        println!("    [trace] +{} ms {what}", start.elapsed().as_millis());
    }
}

const TRANSFORMS_DIR: &str = "transforms";
const METRICS_DIR: &str = "metrics";
const CONFIG_FILE: &str = "pinkward.toml";

#[derive(Debug, Clone)]
pub struct Model {
    pub name: String,
    pub path: PathBuf,
    pub sql: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Materialized {
    Table,
    /// `-- materialized: view`: a temporary view, computed by whoever reads it (filters reach the Parquet files).
    View,
}

impl Model {
    /// `-- materialized: view` makes the model a view instead of a table (the default).
    pub fn materialized(&self) -> Result<Materialized> {
        match metrics::parse_header(&self.sql)
            .get("materialized")
            .map(|v| v.to_lowercase())
            .as_deref()
        {
            None | Some("table") => Ok(Materialized::Table),
            Some("view") => Ok(Materialized::View),
            Some(other) => bail!(
                "{}: `-- materialized:` must be table or view, got {other:?}",
                self.path.display()
            ),
        }
    }

    /// `-- unique_key: match_key` makes the model incremental: each pass only computes the rows of the lots it has
    /// not seen yet (the incremental tables it reads show the new keys only), deletes the rows whose key comes
    /// back, and appends the new ones. `-- unique_key: player_id` (a key that spans lots) computes again every row
    /// of the players found in the new lots, from all their rows.
    pub fn unique_key(&self) -> Option<String> {
        metrics::parse_header(&self.sql)
            .get("unique_key")
            .cloned()
            .filter(|k| !k.is_empty())
    }

    /// `-- threads: 4` caps DuckDB's threads for this model, for the ones that do not fit in memory_limit.
    pub fn threads(&self) -> Option<u32> {
        metrics::parse_header(&self.sql)
            .get("threads")
            .and_then(|v| v.parse().ok())
            .filter(|&n| n > 0)
    }
}

/// Removes comments, and optionally blanks out string literals.
pub fn strip_sql(sql: &str, blank_strings: bool) -> String {
    let chars: Vec<char> = sql.chars().collect();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '-' && next == Some('-') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            i += 2;
            while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i += 2;
            out.push(' ');
        } else if c == '\'' {
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\'' {
                    if chars.get(i + 1) == Some(&'\'') {
                        i += 2;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            i += 1;
            if blank_strings {
                out.push_str("''");
            } else {
                out.extend(&chars[start..i.min(chars.len())]);
            }
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// Names the SQL reads as tables or views: whole words that are not a qualified column (`p.players`), an alias
/// (`AS players`) or a CTE of the query itself (`WITH players AS (…)` shadows the model of that name, and the
/// columns listed in `players(a, b) AS (…)` are not tables). Reference models unqualified.
pub(crate) fn references(sql: &str) -> BTreeSet<String> {
    let stripped = strip_sql(sql, true);
    let mut tokens: Vec<String> = vec![];
    let mut word = String::new();
    for c in stripped.chars() {
        if c.is_alphanumeric() || c == '_' {
            word.push(c);
        } else {
            if !word.is_empty() {
                tokens.push(std::mem::take(&mut word).to_lowercase());
            }
            if !c.is_whitespace() {
                tokens.push(c.to_string());
            }
        }
    }
    if !word.is_empty() {
        tokens.push(word.to_lowercase());
    }
    let at = |k: usize| tokens.get(k).map(String::as_str).unwrap_or("");
    let is_word = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || c == '_');
    let mut ctes: BTreeSet<&str> = BTreeSet::new();
    let mut skip = vec![false; tokens.len()];
    for k in 0..tokens.len() {
        if !is_word(at(k)) {
            continue;
        }
        // `name AS (`, `name AS MATERIALIZED (`, `name AS NOT MATERIALIZED (`
        let cte_body = |j: usize| {
            at(j) == "as"
                && (at(j + 1) == "("
                    || (at(j + 1) == "materialized" && at(j + 2) == "(")
                    || (at(j + 1) == "not" && at(j + 2) == "materialized" && at(j + 3) == "("))
        };
        if cte_body(k + 1) {
            ctes.insert(at(k));
        } else if at(k + 1) == "(" {
            let mut depth = 0;
            let mut end = k + 1;
            while end < tokens.len() {
                match at(end) {
                    "(" => depth += 1,
                    ")" => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                end += 1;
            }
            if cte_body(end + 1) {
                ctes.insert(at(k));
                skip[k + 1..end].iter_mut().for_each(|s| *s = true);
            }
        }
    }
    (0..tokens.len())
        .filter(|&k| {
            let t = at(k);
            is_word(t)
                && !skip[k]
                && !ctes.contains(t)
                && !(k > 0 && (at(k - 1) == "." || at(k - 1) == "as"))
                && at(k + 1) != "("
        })
        .map(|k| tokens[k].clone())
        .collect()
}

pub fn discover(dir: &Path) -> Result<Vec<Model>> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
        for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
            let p = entry?.path();
            if p.is_dir() {
                walk(&p, out)?;
            } else if p.extension().is_some_and(|x| x == "sql") {
                out.push(p);
            }
        }
        Ok(())
    }
    let mut files = vec![];
    walk(dir, &mut files)?;
    files.sort();
    let mut models: Vec<Model> = vec![];
    for path in files {
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        if let Some(other) = models.iter().find(|m| m.name == name) {
            bail!(
                "two transforms are named {name:?}: {} and {}",
                other.path.display(),
                path.display()
            );
        }
        let sql = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        models.push(Model { name, path, sql });
    }
    Ok(models)
}

/// Direct dependencies of each model: the other models whose name it mentions as a whole word.
fn direct_deps(models: &[Model]) -> Vec<BTreeSet<usize>> {
    let names: BTreeMap<String, usize> = models
        .iter()
        .enumerate()
        .map(|(i, m)| (m.name.to_lowercase(), i))
        .collect();
    models
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let ids = references(&m.sql);
            names
                .iter()
                .filter(|(n, &j)| j != i && ids.contains(*n))
                .map(|(_, &j)| j)
                .collect()
        })
        .collect()
}

/// Indexes into `models`, dependencies first.
pub fn topo_sort(models: &[Model]) -> Result<Vec<usize>> {
    let deps = direct_deps(models);
    let mut done = vec![false; models.len()];
    let mut order = vec![];
    while order.len() < models.len() {
        let mut ready: Vec<usize> = (0..models.len())
            .filter(|&i| !done[i] && deps[i].iter().all(|&d| done[d]))
            .collect();
        if ready.is_empty() {
            let stuck: Vec<&str> = (0..models.len())
                .filter(|&i| !done[i])
                .map(|i| models[i].name.as_str())
                .collect();
            bail!("dependency cycle between transforms: {}", stuck.join(", "));
        }
        ready.sort_by(|&a, &b| models[a].name.cmp(&models[b].name));
        for i in ready {
            done[i] = true;
            order.push(i);
        }
    }
    Ok(order)
}

fn sql_literal(name: &str, v: &toml::Value) -> Result<String> {
    Ok(match v {
        toml::Value::Integer(i) => i.to_string(),
        toml::Value::Float(f) => f.to_string(),
        toml::Value::Boolean(b) => b.to_string(),
        toml::Value::String(s) => format!("'{}'", s.replace('\'', "''")),
        _ => bail!("param {name}: only numbers, booleans and strings are supported"),
    })
}

fn setup(conn: &Connection, cfg: &Config) -> Result<()> {
    let tmp = cfg.storage.dir.join("tmp");
    std::fs::create_dir_all(&tmp)?;
    crate::keys::install(conn)?;
    conn.execute_batch(&format!(
        "SET preserve_insertion_order = false; SET checkpoint_threshold = '4GB'; SET parquet_metadata_cache = true; SET memory_limit = '{0}'; SET VARIABLE pw_memory_limit = '{0}'; SET temp_directory = '{1}';
         CREATE TABLE IF NOT EXISTS _state_models(model VARCHAR PRIMARY KEY, fingerprint VARCHAR);
         CREATE TABLE IF NOT EXISTS _state_lots(model VARCHAR, lot VARCHAR, PRIMARY KEY (model, lot));
         CREATE TABLE IF NOT EXISTS _state_fit(model VARCHAR PRIMARY KEY, input_rows BIGINT);
         ALTER TABLE _state_fit ADD COLUMN IF NOT EXISTS source_rows BIGINT;
         CREATE TABLE IF NOT EXISTS _state_gen(model VARCHAR PRIMARY KEY, gen BIGINT, ver BIGINT);",
        cfg.storage.memory_limit.replace('\'', ""),
        tmp.display().to_string().replace('\'', "''"),
    ))?;
    // Before the flat Parquet lots, `riot_*` were tables of this database: they are views now.
    for d in DEFS {
        if table_exists(conn, d.name)? {
            conn.execute_batch(&format!("DROP TABLE {}", d.name))?;
        }
    }
    conn.execute_batch("DELETE FROM _state_lots WHERE model LIKE 'riot_%'")?;
    metrics::migrate_runs(conn)?;
    for (name, v) in &cfg.params {
        if !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            bail!("invalid param name {name:?}");
        }
        conn.execute_batch(&format!("SET VARIABLE {name} = {}", sql_literal(name, v)?))?;
    }
    Ok(())
}

/// Every flat lot on disk, as paths relative to the riot dir (`riot_frames/date=…/lot-….parquet`).
pub(crate) fn list_lots(riot: &Path) -> Vec<String> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.filter_map(|e| e.ok()) {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out);
            } else if p.extension().is_some_and(|x| x == "parquet") {
                if let Ok(rel) = p.strip_prefix(root) {
                    out.push(rel.to_string_lossy().into_owned());
                }
            }
        }
    }
    let mut out = vec![];
    walk(riot, riot, &mut out);
    out.sort();
    out
}

/// Rows of the lots of these flat tables, from the Parquet footers. A lot never changes once written (a prune rewrites
/// it: its size and time change), so the count of each file is kept in `_state_lot_rows`: every pass read every footer
/// again (40 s on 10,000 lots, in a process that had not read them yet).
fn flat_rows(
    conn: &Connection,
    riot: &Path,
    lots: &[String],
    tables: &BTreeSet<usize>,
) -> Result<i64> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS _state_lot_rows(lot VARCHAR PRIMARY KEY, len BIGINT, mtime BIGINT, rows BIGINT)",
    )?;
    let mut known: std::collections::HashMap<String, (i64, i64, i64)> = Default::default();
    {
        let mut stmt = conn.prepare("SELECT lot, len, mtime, rows FROM _state_lot_rows")?;
        for row in stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?, r.get(3)?)))
        })? {
            let (lot, v) = row?;
            known.insert(lot, v);
        }
    }
    let mut n = 0;
    let mut fresh: Vec<(String, i64, i64, i64)> = vec![];
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for &t in tables {
        for l in table_lots(lots, DEFS[t].name) {
            seen.insert(l);
            let path = riot.join(l);
            let meta = std::fs::metadata(&path).with_context(|| format!("opening {l}"))?;
            let mtime = meta
                .modified()
                .ok()
                .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_micros() as i64);
            let len = meta.len() as i64;
            if let Some(&(l0, m0, rows)) = known.get(l.as_str()) {
                if (l0, m0) == (len, mtime) {
                    n += rows;
                    continue;
                }
            }
            let file = std::fs::File::open(&path).with_context(|| format!("opening {l}"))?;
            let reader = parquet::file::reader::SerializedFileReader::new(file)
                .with_context(|| format!("reading the footer of {l}"))?;
            let rows = parquet::file::reader::FileReader::metadata(&reader)
                .file_metadata()
                .num_rows();
            fresh.push((l.clone(), len, mtime, rows));
            n += rows;
        }
    }
    // Lots of these tables that are gone (merged, pruned to nothing).
    let gone: Vec<String> = known
        .keys()
        .filter(|k| {
            tables
                .iter()
                .any(|&t| k.starts_with(&format!("{}/", DEFS[t].name)))
                && !seen.contains(k.as_str())
        })
        .map(|k| format!("'{}'", k.replace('\'', "''")))
        .collect();
    for chunk in gone.chunks(1000) {
        conn.execute_batch(&format!(
            "DELETE FROM _state_lot_rows WHERE lot IN ({})",
            chunk.join(", ")
        ))?;
    }
    if !fresh.is_empty() {
        let lots: Vec<String> = fresh
            .iter()
            .map(|(l, ..)| format!("'{}'", l.replace('\'', "''")))
            .collect();
        for chunk in lots.chunks(1000) {
            conn.execute_batch(&format!(
                "DELETE FROM _state_lot_rows WHERE lot IN ({})",
                chunk.join(", ")
            ))?;
        }
        let mut app = conn.appender("_state_lot_rows")?;
        for (l, len, mtime, rows) in &fresh {
            app.append_row(duckdb::params![l, len, mtime, rows])?;
        }
        app.flush()?;
    }
    Ok(n)
}

/// The lots of one flat table.
pub(crate) fn table_lots<'a>(lots: &'a [String], table: &str) -> impl Iterator<Item = &'a String> {
    let prefix = format!("{table}/");
    lots.iter().filter(move |l| l.starts_with(&prefix))
}

/// (Re)defines the view `riot_*` of one table over the given files. Lots written at different times may have
/// different columns: `union_by_name` fills the gaps with NULL, and the seed columns exist even before the first lot.
fn riot_view(conn: &Connection, riot: &Path, d: &Def, files: &[&String]) -> Result<()> {
    let seed = seed_columns(d.seed);
    let sql = if files.is_empty() {
        format!(
            "CREATE OR REPLACE TEMP VIEW {} AS SELECT {seed} WHERE false",
            d.name
        )
    } else {
        let files = files
            .iter()
            .map(|l| {
                format!(
                    "'{}'",
                    riot.join(l).display().to_string().replace('\'', "''")
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let read = format!(
            "SELECT * FROM read_parquet([{files}], union_by_name = true, hive_partitioning = false)"
        );
        // The union with the seed columns costs every query that reads the view (10 ms on riot_participants and its
        // 300 columns): it is left out when the lots already have every seed column, with the seed's type.
        let mut stmt = conn.prepare(&format!("DESCRIBE {read}"))?;
        let have: BTreeSet<(String, String)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?.to_lowercase(),
                    r.get::<_, String>(1)?,
                ))
            })?
            .collect::<Result<_, _>>()?;
        let covered = d.seed.split(", ").all(|c| {
            c.rsplit_once(' ').is_some_and(|(n, ty)| {
                have.contains(&(n.trim_matches('"').to_lowercase(), ty.to_string()))
            })
        });
        if covered {
            format!("CREATE OR REPLACE TEMP VIEW {} AS {read}", d.name)
        } else {
            format!(
                "CREATE OR REPLACE TEMP VIEW {} AS SELECT * FROM (SELECT {seed} WHERE false) UNION ALL BY NAME {read}",
                d.name
            )
        }
    };
    conn.execute_batch(&sql)
        .with_context(|| format!("creating view {}", d.name))
}

/// Exposes each flat table as a view `riot_*` over the given lots.
#[allow(dead_code)]
pub(crate) fn riot_views(conn: &Connection, riot: &Path, lots: &[String]) -> Result<()> {
    for d in DEFS {
        let files: Vec<&String> = table_lots(lots, d.name).collect();
        riot_view(conn, riot, d, &files)?;
    }
    Ok(())
}

/// `a BIGINT, b VARCHAR` → `NULL::BIGINT AS a, NULL::VARCHAR AS b`
fn seed_columns(seed: &str) -> String {
    seed.split(", ")
        .map(|c| {
            let (name, ty) = c.rsplit_once(' ').expect("seed column: name TYPE");
            format!("NULL::{ty} AS {name}")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Does this flat table have a column of that name?
fn has_column(d: &Def, col: &str) -> bool {
    d.seed.split(", ").any(|c| {
        c.rsplit_once(' ')
            .is_some_and(|(n, _)| n.trim_matches('"').eq_ignore_ascii_case(col))
    })
}

fn hash_of<T: std::hash::Hash>(v: T) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// A model table of the main database (a temporary view of the same name does not count).
pub(crate) fn table_exists(conn: &Connection, name: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT count(*) FROM duckdb_tables() WHERE table_name = ? AND schema_name = 'main' AND NOT temporary AND database_name = current_database()",
        [name],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

/// Row count and order-independent hash of a table: tells whether a rebuild changed anything.
fn content_hash(conn: &Connection, name: &str) -> Result<(i64, String)> {
    Ok(conn.query_row(
        &format!("SELECT count(*), coalesce(sum(hash(t)::HUGEINT), 0)::VARCHAR FROM {name} t"),
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

/// What a pass did to one model.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Outcome {
    View,
    Skipped,
    /// Rebuilt from every lot.
    Full,
    /// Rebuilt, and the result is identical to the previous one: nothing downstream has to move.
    Unchanged,
    /// Only the rows of the new lots were computed (number of lots).
    Appended(usize),
}

/// What the models are made of, worked out once per pass.
struct Plan<'a> {
    models: &'a [Model],
    /// Comment-free SQL.
    sql: Vec<String>,
    view: Vec<bool>,
    /// `unique_key` of the incremental models (fitted models are always complete).
    key: Vec<Option<String>>,
    /// Keyed by a key that spans lots (`player_id`): the keys of the new lots are computed again from all their rows.
    partition: Vec<bool>,
    /// Everything whose content feeds the model: the models it names, and, through the views among them, what they name.
    feeds: Vec<BTreeSet<usize>>,
    /// Flat tables read by the model or by the views it reads.
    riot_sources: Vec<BTreeSet<usize>>,
    /// Flat tables anywhere upstream (through tables too).
    riot_closure: Vec<BTreeSet<usize>>,
    /// Some incremental model reads it (through views or not).
    watched: Vec<bool>,
}

impl<'a> Plan<'a> {
    fn new(models: &'a [Model], order: &[usize]) -> Result<Self> {
        let n = models.len();
        let deps = direct_deps(models);
        let ids: Vec<BTreeSet<String>> = models.iter().map(|m| references(&m.sql)).collect();
        let mut view = vec![false; n];
        let mut key = vec![None; n];
        for (i, m) in models.iter().enumerate() {
            let is_view = m.materialized()? == Materialized::View;
            let fit = crate::fit::spec(&m.sql)?.is_some();
            if is_view && (fit || m.unique_key().is_some()) {
                bail!(
                    "{}: a view cannot be incremental or fitted (`-- materialized: view`)",
                    m.path.display()
                );
            }
            view[i] = is_view;
            if !fit {
                key[i] = m.unique_key();
            }
            if let Some(k) = &key[i] {
                if !k.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    bail!("{}: invalid unique_key {k:?}", m.path.display());
                }
            }
        }
        let own_riot: Vec<BTreeSet<usize>> = ids
            .iter()
            .map(|ids| {
                (0..DEFS.len())
                    .filter(|&t| ids.contains(&DEFS[t].name.to_lowercase()))
                    .collect()
            })
            .collect();
        let mut feeds = vec![BTreeSet::new(); n];
        let mut riot_sources = vec![BTreeSet::new(); n];
        let mut riot_closure = vec![BTreeSet::new(); n];
        for &i in order {
            let mut f = BTreeSet::new();
            let mut src = own_riot[i].clone();
            let mut clo = own_riot[i].clone();
            for &d in &deps[i] {
                f.insert(d);
                clo.extend(riot_closure[d].iter().copied());
                if view[d] {
                    f.extend(feeds[d].iter().copied());
                    src.extend(riot_sources[d].iter().copied());
                }
            }
            feeds[i] = f;
            riot_sources[i] = src;
            riot_closure[i] = clo;
        }
        let mut watched = vec![false; n];
        for j in 0..n {
            if key[j].is_some() {
                for &d in &feeds[j] {
                    watched[d] = true;
                }
            }
        }
        let partition = key
            .iter()
            .map(|k| k.as_deref().is_some_and(|k| !keys::per_lot(k)))
            .collect();
        let sql = models
            .iter()
            .map(|m| {
                strip_sql(&m.sql, false)
                    .trim()
                    .trim_end_matches(';')
                    .to_string()
            })
            .collect();
        Ok(Plan {
            models,
            sql,
            view,
            key,
            partition,
            feeds,
            riot_sources,
            riot_closure,
            watched,
        })
    }

    /// Changes when the SQL, a param, or the SQL of a view it reads changes: the model must then be rebuilt from every lot.
    fn fingerprint(&self, i: usize, cfg: &Config) -> String {
        let mut views: Vec<(&str, &str)> = self.feeds[i]
            .iter()
            .filter(|&&d| self.view[d])
            .map(|&d| (self.models[d].name.as_str(), self.sql[d].as_str()))
            .collect();
        views.sort();
        let fp = format!(
            "{:016x}",
            hash_of((&self.sql[i], format!("{:?}", cfg.params), views))
        );
        if self.arrival(i, cfg.storage.arrival) {
            format!("{fp}-arrival")
        } else {
            fp
        }
    }

    /// What each metric reads: the incremental tables (with their key), the other tables, the SQL of the views.
    fn metric_deps(&self, metrics: &[metrics::Metric]) -> Vec<metrics::Deps> {
        let names: BTreeMap<String, usize> = self
            .models
            .iter()
            .enumerate()
            .map(|(i, m)| (m.name.to_lowercase(), i))
            .collect();
        metrics
            .iter()
            .map(|m| {
                let ids = references(&m.sql);
                let mut set: BTreeSet<usize> = BTreeSet::new();
                let mut raw = DEFS.iter().any(|d| ids.contains(&d.name.to_lowercase()));
                for (n, &j) in &names {
                    if ids.contains(n) {
                        set.insert(j);
                        if self.view[j] {
                            set.extend(self.feeds[j].iter().copied());
                            raw |= !self.riot_sources[j].is_empty();
                        }
                    }
                }
                let mut d = metrics::Deps {
                    raw,
                    ..Default::default()
                };
                for j in set {
                    let name = self.models[j].name.clone();
                    if self.view[j] {
                        d.views.push(format!("{name}: {}", self.sql[j]));
                    } else if let Some(k) = &self.key[j] {
                        d.incremental.push((name, k.clone()));
                    } else {
                        d.complete.push(name);
                    }
                }
                d
            })
            .collect()
    }

    /// The flat tables the metrics read, directly or through views.
    fn metric_riot(&self, metrics: &[metrics::Metric]) -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        for m in metrics {
            let ids = references(&m.sql);
            out.extend((0..DEFS.len()).filter(|&t| ids.contains(&DEFS[t].name.to_lowercase())));
            for (j, model) in self.models.iter().enumerate() {
                if self.view[j] && ids.contains(&model.name.to_lowercase()) {
                    out.extend(self.riot_sources[j].iter().copied());
                }
            }
        }
        out
    }

    /// Incremental models whose tables the incremental model `i` reads: the ones keyed like it is (by lot, or by a
    /// key that spans lots).
    fn incremental_upstream(&self, i: usize) -> Vec<usize> {
        self.feeds[i]
            .iter()
            .copied()
            .filter(|&d| self.key[d].is_some() && self.partition[d] == self.partition[i])
            .collect()
    }

    /// The table carries `_arrival`: an incremental model keyed by lot, with `[storage] arrival`.
    fn arrival(&self, i: usize, on: bool) -> bool {
        on && self.key[i].is_some() && !self.partition[i]
    }
}

/// The keys of some lots: the filter on them (`IN (...)`) and their arrival numbers.
#[derive(Debug, Clone)]
struct KeySet {
    filter: String,
    arrivals: Vec<i64>,
}

/// The state of the models (`_state_models`, `_state_lots`, `_state_gen`), read once when a pass starts and written
/// once when its models are done: the pass is one transaction, and a few statements per model on these tables were a
/// tenth of a pass on a hundred games.
#[derive(Default)]
struct Book {
    fingerprints: BTreeMap<String, String>,
    lots: BTreeMap<String, BTreeSet<String>>,
    /// To write: the fingerprints that changed, the models whose lots start again (rebuilt), the lots computed, the
    /// generations to move.
    dirty: BTreeSet<String>,
    reset: BTreeSet<String>,
    computed: Vec<(String, String)>,
    generations: Vec<(String, bool)>,
}

impl Book {
    fn read(conn: &Connection) -> Result<Self> {
        let mut book = Book::default();
        let mut stmt = conn.prepare("SELECT model, fingerprint FROM _state_models")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (model, fp) = row?;
            book.fingerprints.insert(model, fp);
        }
        let mut stmt = conn.prepare("SELECT model, lot FROM _state_lots")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (model, lot) = row?;
            book.lots.entry(model).or_default().insert(lot);
        }
        Ok(book)
    }

    fn matches(&self, model: &str, fp: &str) -> bool {
        self.fingerprints.get(model).is_some_and(|f| f == fp)
    }

    /// The model's table is what this fingerprint gives.
    fn fingerprint(&mut self, model: &str, fp: &str) {
        self.fingerprints.insert(model.to_string(), fp.to_string());
        self.dirty.insert(model.to_string());
    }

    /// The model was computed with this fingerprint: rebuilt from scratch (`full`) or extended with `lots`.
    fn computed(&mut self, model: &str, fp: &str, full: bool, lots: &[&String]) {
        self.fingerprint(model, fp);
        if full {
            self.reset.insert(model.to_string());
            self.computed.retain(|(m, _)| m != model);
        }
        self.computed
            .extend(lots.iter().map(|l| (model.to_string(), l.to_string())));
        self.generations.push((model.to_string(), full));
    }

    fn write(&mut self, conn: &Connection) -> Result<()> {
        let list = |names: &mut dyn Iterator<Item = &String>| {
            names
                .map(|n| format!("'{}'", n.replace('\'', "''")))
                .collect::<Vec<_>>()
                .join(", ")
        };
        if !self.reset.is_empty() {
            conn.execute_batch(&format!(
                "DELETE FROM _state_lots WHERE model IN ({})",
                list(&mut self.reset.iter())
            ))?;
        }
        let mut app = conn.appender("_state_lots")?;
        app.append_rows(self.computed.iter().map(|(m, l)| [m.as_str(), l.as_str()]))?;
        app.flush()?;
        if !self.dirty.is_empty() {
            let fps: Vec<String> = self
                .dirty
                .iter()
                .map(|m| {
                    format!(
                        "('{}', '{}')",
                        m.replace('\'', "''"),
                        self.fingerprints[m].replace('\'', "''")
                    )
                })
                .collect();
            conn.execute_batch(&format!(
                "INSERT OR REPLACE INTO _state_models VALUES {}",
                fps.join(", ")
            ))?;
        }
        if !self.generations.is_empty() {
            // What the metrics stage reads: when a table was rebuilt (generation) or extended (version).
            let gens: Vec<String> = self
                .generations
                .iter()
                .map(|(m, full)| format!("('{}', {}, 1)", m.replace('\'', "''"), *full as i64))
                .collect();
            conn.execute_batch(&format!(
                "INSERT INTO _state_gen VALUES {} ON CONFLICT (model) DO UPDATE SET gen = _state_gen.gen + excluded.gen, ver = _state_gen.ver + 1",
                gens.join(", ")
            ))?;
        }
        self.dirty.clear();
        self.reset.clear();
        self.computed.clear();
        self.generations.clear();
        Ok(())
    }

    /// A model that became a view.
    fn forget(&mut self, model: &str) {
        self.fingerprints.remove(model);
        self.lots.remove(model);
    }
}

/// How a `riot_*` view is currently defined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RiotMode {
    /// Seed columns, no rows: enough to create a view over it.
    Empty,
    Full,
    /// Only some lots, identified by a hash of their list.
    Subset(u64),
}

/// State of a pass that lives across models.
struct State {
    /// Name of the main database, to name a table that a temporary view of the same name hides.
    db_name: String,
    riot: Vec<Option<RiotMode>>,
    /// Models whose table changed during the pass, and those rebuilt from scratch with a different result.
    changed: BTreeSet<usize>,
    rebuilt: BTreeSet<usize>,
    /// Temporary objects hiding upstream tables while an incremental model runs (and whether the table carries
    /// `_arrival`, to hide again once unmasked).
    masks: Vec<(String, bool)>,
    /// Keys of the new lots, by key column: each lot is read once per pass (`_lot_<col>`), and the models that read
    /// the same lots share `_keys_<col>` and `_arr_<col>`.
    lots_read: BTreeMap<String, BTreeSet<String>>,
    key_sets: BTreeMap<String, (u64, KeySet)>,
    first_seen: BTreeMap<(String, u64), bool>,
    /// Columns of the model tables, read when a mask needs them.
    columns: BTreeMap<String, BTreeSet<String>>,
    book: Book,
    /// Trial: incremental tables carry `_arrival` (`storage.arrival`).
    arrival: bool,
}

impl State {
    fn set_riot(
        &mut self,
        conn: &Connection,
        riot: &Path,
        lots: &[String],
        table: usize,
        mode: RiotMode,
        files: &[&String],
    ) -> Result<()> {
        if self.riot[table] == Some(mode) {
            return Ok(());
        }
        let d = &DEFS[table];
        match mode {
            RiotMode::Empty => riot_view(conn, riot, d, &[])?,
            RiotMode::Full => {
                riot_view(conn, riot, d, &table_lots(lots, d.name).collect::<Vec<_>>())?
            }
            RiotMode::Subset(_) => {
                let own: Vec<&String> = files
                    .iter()
                    .copied()
                    .filter(|l| l.starts_with(&format!("{}/", d.name)))
                    .collect();
                riot_view(conn, riot, d, &own)?
            }
        }
        self.riot[table] = Some(mode);
        Ok(())
    }

    /// The incremental tables hold `_arrival`; the SQL of the models reads them through a view without it.
    fn hide_arrival(&self, conn: &Connection, name: &str) {
        let db = self.db_name.replace('"', "\"\"");
        let _ = conn.execute_batch(&format!(
            "CREATE OR REPLACE TEMP VIEW {name} AS SELECT * EXCLUDE (_arrival) FROM \"{db}\".main.{name}"
        ));
    }

    fn drop_masks(&mut self, conn: &Connection) {
        for (m, arrival) in std::mem::take(&mut self.masks) {
            let _ = conn.execute_batch(&format!("DROP VIEW IF EXISTS temp.main.{m}"));
            if arrival {
                self.hide_arrival(conn, &m);
            }
        }
    }

    /// The keys of `col` found in these lots (a derived key, `match_key`, is computed on the distinct values of its
    /// flat column only), in `_keys_<col>`, with their arrival numbers in `_arr_<col>` (the timestamp of the lot each
    /// came in).
    fn keys_of(
        &mut self,
        conn: &Connection,
        riot: &Path,
        col: &str,
        typed: &str,
        files: &[&String],
    ) -> Result<KeySet> {
        let id = hash_of(files);
        if let Some((done, ks)) = self.key_sets.get(col) {
            if *done == id {
                return Ok(ks.clone());
            }
        }
        let read = self.lots_read.entry(col.to_string()).or_default();
        let new: Vec<&String> = files
            .iter()
            .copied()
            .filter(|l| !read.contains(*l))
            .collect();
        let table = format!("_lot_{col}");
        if read.is_empty() {
            // Typed like the key: the flat column comes from a view that has it.
            conn.execute_batch(&format!(
                "CREATE OR REPLACE TEMP TABLE {table} AS SELECT NULL::VARCHAR AS lot, {} AS k, NULL::BIGINT AS a FROM {typed} WHERE false",
                keys::derive(col, &format!("\"{}\"", keys::source(col)))
            ))?;
        }
        if !new.is_empty() {
            conn.execute_batch(&format!(
                "INSERT INTO {table} {}",
                lot_keys_query(riot, col, &new)
            ))?;
            read.extend(new.iter().map(|l| l.to_string()));
        }
        let lots = if files.is_empty() {
            "NULL".to_string()
        } else {
            files
                .iter()
                .map(|l| format!("'{}'", l.replace('\'', "''")))
                .collect::<Vec<_>>()
                .join(", ")
        };
        conn.execute_batch(&format!(
            "CREATE OR REPLACE TEMP TABLE _keys_{col} AS SELECT DISTINCT k AS \"{col}\" FROM {table} WHERE lot IN ({lots});
             CREATE OR REPLACE TEMP TABLE _arr_{col} AS SELECT k, min(a) AS a FROM {table} WHERE lot IN ({lots}) GROUP BY k;"
        ))?;
        let mut stmt = conn.prepare(&format!("SELECT DISTINCT a FROM _arr_{col}"))?;
        let arrivals = stmt
            .query_map([], |r| r.get::<_, i64>(0))?
            .collect::<Result<_, _>>()?;
        let ks = KeySet {
            filter: key_filter(conn, col)?,
            arrivals,
        };
        self.key_sets.insert(col.to_string(), (id, ks.clone()));
        Ok(ks)
    }

    /// Has the table `name` of the main database a column `col`? (A table rebuilt during the pass keeps its columns
    /// unless its SQL changed, which rebuilds what reads it.)
    fn has_column(&mut self, conn: &Connection, name: &str, col: &str) -> Result<bool> {
        if !self.columns.contains_key(name) {
            let mut stmt = conn.prepare(
                "SELECT lower(column_name) FROM duckdb_columns() WHERE table_name = ? AND schema_name = 'main' AND database_name = ?",
            )?;
            let cols = stmt
                .query_map([name, self.db_name.as_str()], |r| r.get::<_, String>(0))?
                .collect::<Result<_, _>>()?;
            self.columns.insert(name.to_string(), cols);
        }
        Ok(self.columns[name].contains(&col.to_lowercase()))
    }

    /// At the end of a pass: the key tables.
    fn drop_keys(&mut self, conn: &Connection) {
        for col in std::mem::take(&mut self.lots_read).into_keys() {
            let _ = conn.execute_batch(&format!(
                "DROP TABLE IF EXISTS temp.main._lot_{col}; DROP TABLE IF EXISTS temp.main._keys_{col}; DROP TABLE IF EXISTS temp.main._arr_{col};"
            ));
        }
        self.key_sets.clear();
        self.first_seen.clear();
    }
}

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
    let metric_list = metrics::load(metrics_dir)?;
    let rating_list = ratings::load(&metrics_dir.with_file_name("ratings"), &metric_list)?;
    let riot = cfg.riot_dir();
    let db_name: String = db.with(|conn| {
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
        book: db.with(Book::read)?,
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
                .with(|conn| {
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
                println!("  {}: view", m.name);
                None
            } else {
                let rows = db.with(|c| {
                    Ok(
                        c.query_row(&format!("SELECT count(*) FROM {}", m.name), [], |r| {
                            r.get::<_, i64>(0)
                        })?,
                    )
                })?;
                match &outcome {
                    Outcome::Full => {
                        println!("  {}: {rows} rows, rebuilt ({:.1?})", m.name, t.elapsed())
                    }
                    Outcome::Unchanged => println!(
                        "  {}: {rows} rows, rebuilt, unchanged ({:.1?})",
                        m.name,
                        t.elapsed()
                    ),
                    Outcome::Appended(n) => {
                        println!("  {}: {rows} rows, +{n} lots ({:.1?})", m.name, t.elapsed())
                    }
                    _ => println!("  {}: {rows} rows, up to date", m.name),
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
        db.with(|conn| {
            st.book.write(conn)?;
            st.drop_keys(conn);
            for t in plan.metric_riot(&metric_list) {
                st.set_riot(conn, &riot, &lots, t, RiotMode::Full, &[])?;
            }
            Ok(())
        })?;
        println!("  transforms: {:.1?}", started.elapsed());
        mark("transforms");
        let params = format!("{:?}", cfg.params);
        let deps = plan.metric_deps(&metric_list);
        let stage = metrics::Stage {
            deps: &deps,
            params: params.clone(),
            db_name: st.db_name.clone(),
            arrival: cfg.storage.arrival,
        };
        let out = metrics::build_stage(
            db,
            &metric_list,
            Some(&stage),
            &ratings::weighted(&rating_list),
        )?;
        runs.extend(out.runs);
        // Ratings weigh the metrics' percentiles: without metrics there is nothing to rate.
        if !metric_list.is_empty() {
            runs.push(ratings::build_stage(
                db,
                &rating_list,
                &params,
                out.changed,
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
        db.with(|c| {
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
        let _ = db.with(|c| Ok(c.execute_batch("RESET max_vacuum_tasks")?));
        println!("  checkpoint postponed: {e:#}");
    }
    mark("vacuum");
    Ok(report)
}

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

fn step(
    st: &mut State,
    conn: &Connection,
    p: &Plan,
    i: usize,
    cfg: &Config,
    riot: &Path,
    lots: &[String],
) -> Result<Outcome> {
    let m = &p.models[i];
    let sql = p.sql[i].as_str();
    // A temporary view left by an earlier pass (a model that was a view) would hide the table.
    let _ = conn.execute_batch(&format!("DROP VIEW IF EXISTS temp.main.{}", m.name));
    if p.view[i] {
        // Binding the view needs its flat tables to exist, not to hold the lots.
        for &t in &p.riot_sources[i] {
            if st.riot[t].is_none() {
                st.set_riot(conn, riot, lots, t, RiotMode::Empty, &[])?;
            }
        }
        if table_exists(conn, &m.name)? {
            conn.execute_batch(&format!("DROP TABLE {}", m.name))?;
            conn.execute("DELETE FROM _state_models WHERE model = ?", [&m.name])?;
            conn.execute("DELETE FROM _state_lots WHERE model = ?", [&m.name])?;
            st.book.forget(&m.name);
        }
        conn.execute_batch(&format!("CREATE OR REPLACE TEMP VIEW {} AS\n{sql}", m.name))?;
        return Ok(Outcome::View);
    }
    let fp = p.fingerprint(i, cfg);
    let exists = table_exists(conn, &m.name)?;
    let up_changed = p.feeds[i].iter().any(|d| st.changed.contains(d));
    let up_rebuilt = p.feeds[i].iter().any(|d| st.rebuilt.contains(d));
    let Some(key) = &p.key[i] else {
        // Rebuilt only when its SQL, the params, the lots it reads or an upstream table changed.
        let mine: Vec<&String> = p.riot_sources[i]
            .iter()
            .flat_map(|&t| table_lots(lots, DEFS[t].name))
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
                let rows = flat_rows(conn, riot, lots, &p.riot_closure[i])?;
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
        for &t in &p.riot_sources[i] {
            st.set_riot(conn, riot, lots, t, RiotMode::Full, &[])?;
        }
        // An incremental model downstream is rebuilt in full when this one changes: tell when it did not.
        let before = if p.watched[i] && exists {
            Some(content_hash(conn, &m.name)?)
        } else {
            None
        };
        // The table, its state and its generation in one transaction: one commit per model.
        return crate::db::transaction(conn, || -> Result<Outcome> {
            match fit {
                Some(spec) => {
                    let groups = group_sample(st, conn, p, i, &spec)?;
                    let rows = crate::fit::run(conn, &m.name, sql, &spec, groups.as_ref())?;
                    conn.execute(
                        "INSERT OR REPLACE INTO _state_fit VALUES (?, ?, ?)",
                        duckdb::params![m.name, rows, source_rows],
                    )?;
                }
                None => {
                    conn.execute_batch(&format!("CREATE OR REPLACE TABLE {} AS\n{sql}", m.name))?
                }
            }
            if before.is_some_and(|b| content_hash(conn, &m.name).is_ok_and(|a| a == b)) {
                st.book.fingerprint(&m.name, &fp);
                return Ok(Outcome::Unchanged);
            }
            st.book.computed(&m.name, &fp, true, &[]);
            Ok(Outcome::Full)
        });
    };

    let partition = p.partition[i];
    // A model keyed by lot is rebuilt when a table keyed by player it reads changed: its rows are not those of the
    // new lots.
    let up_other = !partition
        && p.feeds[i]
            .iter()
            .any(|&d| p.partition[d] && st.changed.contains(&d));
    let full = !(exists && st.book.matches(&m.name, &fp)) || up_rebuilt || up_other;
    let upstream = p.incremental_upstream(i);
    // Key columns used here: the model's own and the ones of the incremental tables it reads.
    let mut key_cols: Vec<&str> = vec![key.as_str()];
    key_cols.extend(upstream.iter().filter_map(|&u| p.key[u].as_deref()));
    key_cols.sort();
    key_cols.dedup();
    let carries = |t: usize| {
        key_cols
            .iter()
            .any(|c| has_column(&DEFS[t], keys::source(c)))
    };
    let relevant: Vec<usize> = p.riot_closure[i]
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
        .flat_map(|&t| table_lots(lots, DEFS[t].name))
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
    let chunked = full && p.arrival(i, st.arrival);
    let chunks: Vec<Vec<&String>> = if chunked {
        full_chunks(&todo, cfg.storage.compact_lots.max(1))
    } else {
        vec![todo.clone()]
    };
    let mut steps: Vec<(&str, Duration)> = vec![];
    let (mut t_prep, mut t_run) = (Duration::ZERO, Duration::ZERO);
    for (ci, todo) in chunks.iter().enumerate() {
        let mut key_in: BTreeMap<&str, String> = BTreeMap::new();
        let mut arrivals: BTreeMap<&str, Vec<i64>> = BTreeMap::new();
        let t0 = Instant::now();
        if full && !chunked {
            for &t in &p.riot_sources[i] {
                st.set_riot(conn, riot, lots, t, RiotMode::Full, &[])?;
            }
        } else if partition {
            // Every row of the keys found in the new lots: the flat tables show every lot, and the tables upstream
            // that carry the key show the rows of those keys.
            for &t in &p.riot_sources[i] {
                st.set_riot(conn, riot, lots, t, RiotMode::Full, &[])?;
            }
            let src = keys::source(key);
            let tables: Vec<usize> = relevant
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
            let ks = st.keys_of(conn, riot, key, DEFS[tables[0]].name, &files)?;
            mark(&format!("{}: keys {key}", m.name));
            let db = st.db_name.replace('"', "\"\"");
            for &u in p.feeds[i].iter().filter(|&&u| p.key[u].is_some()) {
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
                    "CREATE OR REPLACE TEMP VIEW {name} AS SELECT *{exclude} FROM \"{db}\".main.{name} WHERE \"{key}\" {}",
                    ks.filter
                ))?;
                st.masks.push((name.clone(), p.arrival(u, st.arrival)));
            }
            key_in.insert(key.as_str(), ks.filter);
        } else {
            // The flat tables show the new lots only, and the incremental tables upstream the new keys only.
            let mode = RiotMode::Subset(hash_of(todo));
            for &t in &p.riot_closure[i] {
                st.set_riot(conn, riot, lots, t, mode_for(mode, todo, t), todo)?;
            }
            mark(&format!("{}: riot views", m.name));
            for col in &key_cols {
                let src = keys::source(col);
                let tables: Vec<usize> = relevant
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
                let ks = st.keys_of(conn, riot, col, DEFS[tables[0]].name, &files)?;
                key_in.insert(*col, ks.filter);
                arrivals.insert(*col, ks.arrivals);
                mark(&format!("{}: keys {col}", m.name));
            }
            for &u in &upstream {
                let (name, k) = (&p.models[u].name, p.key[u].as_deref().unwrap_or_default());
                let db = st.db_name.replace('"', "\"\"");
                if chunked && chunks.len() == 1 {
                    // A full rebuild reads every row upstream. Filtering them on the list of every arrival number
                    // kept them all but made the plans slower and hungrier (`fight_player_phase` ran out of memory
                    // at 1,000,000 games).
                    st.hide_arrival(conn, name);
                } else if chunked {
                    // A chunk is a run of consecutive lots: the rows upstream that arrived with it are a range.
                    let (lo, hi) = arrivals[k]
                        .iter()
                        .fold((i64::MAX, i64::MIN), |(lo, hi), &a| (lo.min(a), hi.max(a)));
                    conn.execute_batch(&format!(
                    "CREATE OR REPLACE TEMP VIEW {name} AS SELECT * EXCLUDE (_arrival) FROM \"{db}\".main.{name} WHERE _arrival BETWEEN {lo} AND {hi}"
                ))?;
                } else if st.arrival {
                    // The rows of the new keys are the rows that arrived with the new lots: a range of the table.
                    let list = arrivals[k]
                        .iter()
                        .map(|a| a.to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    conn.execute_batch(&format!(
                    "CREATE OR REPLACE TEMP VIEW {name} AS SELECT * EXCLUDE (_arrival) FROM \"{db}\".main.{name} WHERE _arrival IN ({list})"
                ))?;
                } else {
                    conn.execute_batch(&format!(
                    "CREATE OR REPLACE TEMP VIEW {name} AS SELECT * FROM \"{db}\".main.{name} WHERE \"{k}\" {filter}",
                    filter = key_in[k]
                ))?;
                }
                st.masks.push((name.clone(), st.arrival));
            }
        }
        // A match is never collected twice: the delete is skipped when these lots are where the keys first came.
        let first_seen = if full || partition {
            false
        } else {
            let id = (key.clone(), hash_of(todo));
            match st.first_seen.get(&id) {
                Some(&f) => f,
                None => {
                    let f = keys_first_seen(conn, key, todo)?;
                    st.first_seen.insert(id, f);
                    f
                }
            }
        };
        t_prep += t0.elapsed();
        let t1 = Instant::now();
        let res = crate::db::transaction(conn, || -> Result<()> {
            let db = st.db_name.replace('"', "\"\"");
            // With an arrival number, the zone maps of `_arrival` skip everything but the new rows.
            let with_arrival = |sql: &str| {
                if partition {
                    // Only the rows of the keys: the SELECT may compute others, from the tables it reads in full.
                    format!(
                        "SELECT * FROM ({sql}) WHERE \"{key}\" {}",
                        key_in[key.as_str()]
                    )
                } else if st.arrival && chunked {
                    // A scalar lookup, not a LEFT JOIN: the tables written earlier in the pass (in its transaction)
                    // have no statistics, the model's rows are estimated at a few, and the join was turned around to
                    // build its hash table on them (6.5 s of the 13 s of a chunk of `lane_firsts`, 100,000 games).
                    // On the few games of a lot the join is the cheaper plan.
                    format!(
                    "SELECT s.*, coalesce((SELECT a.a FROM _arr_{key} a WHERE a.k = s.\"{key}\"), 0) AS _arrival FROM ({sql}) s"
                )
                } else if st.arrival {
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
                    "INSERT INTO \"{db}\".main.{name} BY NAME\n{}",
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
                if !chunked && !first_seen {
                    conn.execute_batch(&format!(
                        "DELETE FROM \"{db}\".main.{name} WHERE {key} {filter}",
                        name = m.name,
                        filter = key_in
                            .get(key.as_str())
                            .cloned()
                            .unwrap_or_else(|| format!("IN (SELECT {key} FROM _new)"))
                    ))?;
                }
                steps.push(("delete", t.elapsed()));
                let t = Instant::now();
                conn.execute_batch(&format!(
                    "INSERT INTO \"{db}\".main.{name} BY NAME SELECT * FROM _new; DROP TABLE _new;",
                    name = m.name
                ))?;
                steps.push(("insert", t.elapsed()));
            }
            if partition {
                moved(conn, &m.name, key, !full)?;
            }
            Ok(())
        });
        res?;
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

/// A fit with `max_rows` samples whole groups of its first key (`match_key`): the incremental tables keyed by it that
/// it reads (directly or through views). `None` when it reads none.
fn group_sample(
    st: &State,
    conn: &Connection,
    p: &Plan,
    i: usize,
    spec: &crate::fit::FitSpec,
) -> Result<Option<crate::fit::GroupSample>> {
    let Some(key) = spec.keys.first().filter(|_| spec.max_rows.is_some()) else {
        return Ok(None);
    };
    let tables: Vec<(String, bool)> = p.feeds[i]
        .iter()
        .filter(|&&u| p.key[u].as_deref() == Some(key.as_str()) && !p.partition[u])
        .map(|&u| (p.models[u].name.clone(), p.arrival(u, st.arrival)))
        .collect();
    if tables.is_empty() {
        return Ok(None);
    }
    let db = st.db_name.replace('"', "\"\"");
    // The keys are counted in the smallest of the tables.
    let names = tables
        .iter()
        .map(|(n, _)| format!("'{n}'"))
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
        &format!("SELECT count(DISTINCT \"{key}\") FROM \"{db}\".main.{smallest}"),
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

/// `(lot, k, a)` rows: the lot (relative to the riot dir), a value of a key column and the arrival number of the lot,
/// the timestamp in the file name (`lot-20261214T005047157.parquet`). A derived key is computed once per value of its
/// flat column.
///
/// A game's rows all come in one lot, and a lot writes every match table under the same name: the games of a lot of
/// any of them are read from its twin in `riot_matches` (one row per game) when there is one. Reading them from the
/// lot itself scanned 2.5 billion rows of `riot_kill_damage` (86 s) and 1.2 billion of `riot_events` (45 s) at
/// 1,000,000 games.
fn lot_keys_query(riot: &Path, col: &str, files: &[&String]) -> String {
    let prefix = riot.join("x").display().to_string().chars().count();
    let src = keys::source(col);
    let twin = |l: &str| -> Option<(String, String)> {
        let (table, rest) = l.split_once('/')?;
        let twin = format!("riot_matches/{rest}");
        (src == "match_id" && table != "riot_matches" && riot.join(&twin).is_file())
            .then(|| (table.to_string(), twin))
    };
    // Files read for the keys of lots of one table, by the table they stand for (None: themselves).
    let mut groups: BTreeMap<Option<String>, Vec<String>> = BTreeMap::new();
    for l in files {
        match twin(l) {
            Some((table, path)) => groups.entry(Some(table)).or_default().push(path),
            None => groups.entry(None).or_default().push(l.to_string()),
        }
    }
    let parts: Vec<String> = groups
        .iter()
        .map(|(table, paths)| {
            let list = paths
                .iter()
                .map(|l| format!("'{}'", riot.join(l).display().to_string().replace('\'', "''")))
                .collect::<Vec<_>>()
                .join(", ");
            let lot = match table {
                Some(t) => format!("'{t}' || substr(filename, {})", prefix + "riot_matches".len()),
                None => format!("substr(filename, {prefix})"),
            };
            format!(
                "SELECT {lot} AS lot, \"{src}\" AS v,
                     min(coalesce(TRY_CAST(replace(regexp_extract(filename, 'lot-([0-9T]+)', 1), 'T', '') AS BIGINT), 0)) AS a
                 FROM read_parquet([{list}], union_by_name = true, hive_partitioning = false, filename = true) GROUP BY ALL"
            )
        })
        .collect();
    format!(
        "SELECT lot, {} AS k, a FROM ({})",
        keys::derive(col, "v"),
        parts.join("\nUNION ALL\n")
    )
}

/// A match is never collected twice, so the keys of the lots being read are new, and there is nothing to delete,
/// when `_state_matches` says these lots are where each of them was first collected. Anything else (another key,
/// no such table, a merged lot) keeps the delete.
fn keys_first_seen(conn: &Connection, key: &str, todo: &[&String]) -> Result<bool> {
    if keys::source(key) != "match_id" || !table_exists(conn, "_state_matches")? {
        return Ok(false);
    }
    let names: Vec<String> = todo
        .iter()
        .map(|l| l.rsplit('/').next().unwrap_or(l))
        .map(|n| format!("'{}'", n.replace('\'', "''")))
        .collect();
    if names.is_empty() || names.iter().any(|n| n.contains('+')) {
        return Ok(false);
    }
    // The rows of these lots are read first: deriving the key of every collected match cost 0.4 s per set of lots
    // at 1,000,000 games.
    let others: i64 = conn.query_row(
        &format!(
            "SELECT count(*) FROM _keys_{key} k
             WHERE k.\"{key}\" IS NULL OR k.\"{key}\" NOT IN (SELECT {} FROM _state_matches WHERE lot IN ({}))",
            keys::derive(key, "match_id"),
            names.join(", ")
        ),
        [],
        |r| r.get(0),
    )?;
    Ok(others == 0)
}

/// `IN (...)` over the keys of the new lots (table `_keys_<col>`). A short list of literals becomes a filter on the
/// scan of the big tables (it prunes whole row groups); a long one stays a subquery.
fn key_filter(conn: &Connection, col: &str) -> Result<String> {
    let n: i64 = conn.query_row(&format!("SELECT count(*) FROM _keys_{col}"), [], |r| {
        r.get(0)
    })?;
    if n > 20_000 {
        return Ok(format!("IN (SELECT \"{col}\" FROM _keys_{col})"));
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT \"{col}\"::VARCHAR FROM _keys_{col} WHERE \"{col}\" IS NOT NULL"
    ))?;
    let quoted = !keys::is_integer(col);
    let keys: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .map(|k| {
            k.map(|k| {
                if quoted {
                    format!("'{}'", k.replace('\'', "''"))
                } else {
                    k
                }
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(if keys.is_empty() {
        "IN (SELECT NULL WHERE false)".to_string()
    } else {
        format!("IN ({})", keys.join(", "))
    })
}

/// The mode of a flat table whose view shows the new lots: tables without any new lot show nothing.
fn mode_for(mode: RiotMode, todo: &[&String], t: usize) -> RiotMode {
    let prefix = format!("{}/", DEFS[t].name);
    let mine: Vec<&&String> = todo.iter().filter(|l| l.starts_with(&prefix)).collect();
    match mode {
        RiotMode::Subset(_) => RiotMode::Subset(hash_of(&mine)),
        other => other,
    }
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
    if Path::new("ratings").is_dir() {
        watcher.watch(Path::new("ratings"), RecursiveMode::Recursive)?;
    }
    if Path::new(CONFIG_FILE).exists() {
        watcher.watch(Path::new(CONFIG_FILE), RecursiveMode::NonRecursive)?;
    }
    let mut cfg = cfg.clone();
    loop {
        if let Err(e) = run_pass(cfg.clone(), db.clone()).await {
            eprintln!("transform failed: {e:#}");
        }
        println!("watching {TRANSFORMS_DIR}/, {METRICS_DIR}/ and {CONFIG_FILE}");
        while rx.try_recv().is_ok() {}
        if rx.recv().await.is_none() {
            return Ok(());
        }
        while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(300), rx.recv()).await {}
        match Config::load(Path::new(CONFIG_FILE)) {
            Ok(c) => cfg = c,
            Err(e) => eprintln!("keeping previous config: {e:#}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config, flatten::Batch, serve};

    fn model(name: &str, sql: &str) -> Model {
        Model {
            name: name.into(),
            path: PathBuf::from(format!("{name}.sql")),
            sql: sql.into(),
        }
    }

    #[test]
    fn sorts_dependencies_first() {
        let models = vec![
            model("c", "SELECT * FROM b JOIN a USING (x)"),
            model("b", "SELECT * FROM a"),
            model(
                "a",
                "SELECT 1 AS x -- mentions c in a comment\n, 'and b in a string' AS s",
            ),
        ];
        let order: Vec<&str> = topo_sort(&models)
            .unwrap()
            .into_iter()
            .map(|i| models[i].name.as_str())
            .collect();
        assert_eq!(order, ["a", "b", "c"]);
    }

    #[test]
    fn whole_word_only() {
        let models = vec![
            model("stg", "SELECT 1"),
            model("x", "SELECT stg_other FROM t"),
        ];
        assert!(topo_sort(&models).is_ok());
        let ids = references("SELECT a FROM stg_matches");
        assert!(ids.contains("stg_matches") && !ids.contains("stg"));
    }

    #[test]
    fn materialized_cte_names_are_not_references() {
        let r = references("WITH players AS MATERIALIZED (SELECT 1 FROM stg_x), b AS NOT MATERIALIZED (SELECT 2) SELECT * FROM players, b");
        assert!(!r.contains("players") && !r.contains("b"), "{r:?}");
        assert!(r.contains("stg_x"));
    }

    #[test]
    fn aliases_and_cte_names_are_not_references() {
        let ids = references(
            "WITH players AS (SELECT 1 AS n), p(fights, x) AS (SELECT 2, 3)
             SELECT count(*) AS towers, a.stg_kills, b.col FROM players JOIN stg_kills AS k ON true, lane_minute m",
        );
        // `players` is a CTE of the query, not the model; `towers` is an alias; `a.stg_kills` a column; `fights` a column name
        assert!(ids.contains("stg_kills") && ids.contains("lane_minute"));
        assert!(!ids.contains("players") && !ids.contains("towers") && !ids.contains("fights"));
    }

    #[test]
    fn detects_cycles() {
        let models = vec![
            model("a", "SELECT * FROM b"),
            model("b", "SELECT * FROM a"),
            model("c", "SELECT 1"),
        ];
        let err = topo_sort(&models).unwrap_err().to_string();
        assert!(err.contains("cycle") && err.contains("a, b"), "{err}");
    }

    #[test]
    fn rejects_duplicate_names() {
        let dir = std::env::temp_dir().join(format!("pinkward-dup-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("x")).unwrap();
        std::fs::write(dir.join("one.sql"), "SELECT 1").unwrap();
        std::fs::write(dir.join("x/one.sql"), "SELECT 2").unwrap();
        let err = discover(&dir).unwrap_err().to_string();
        std::fs::remove_dir_all(&dir).ok();
        assert!(err.contains("two transforms are named"), "{err}");
    }

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(name),
        )
        .unwrap()
    }

    fn scalar_f64(db: &Db, sql: &str) -> f64 {
        db.with(|c| Ok(c.query_row(sql, [], |r| r.get::<_, f64>(0))?))
            .unwrap()
    }

    #[test]
    fn full_pipeline_on_fixtures() {
        let tmp = std::env::temp_dir().join(format!("pinkward-it-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        // 3 matches and 2 timelines (EUW1_3 is a remake without timeline), then 2 ranks and 1 account
        let mut lot = Batch::default();
        for (kind, key, file) in [
            ("match", "EUW1_1", "match-EUW1_1.json"),
            ("match", "EUW1_2", "match-EUW1_2.json"),
            ("match", "EUW1_3", "match-EUW1_3.json"),
            ("timeline", "EUW1_1", "timeline-EUW1_1.json"),
            ("timeline", "EUW1_2", "timeline-EUW1_2.json"),
            ("league", "puuid-1", "league-puuid-1.json"),
            ("league", "puuid-6", "league-puuid-6.json"),
            ("account", "puuid-1", "account-puuid-1.json"),
        ] {
            lot.add(kind, key, 1_796_000_000_000_000, &fixture(file))
                .unwrap();
        }
        lot.write(&tmp.join("riot"), "2026-12-13", "lot-1.parquet")
            .unwrap();

        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let cfg = config::Config {
            platform: "euw1".into(),
            region: "europe".into(),
            collect: config::Collect {
                queue: 420,
                history_days: 14,
                max_share: 0.5,
                lot_size: 100,
                interval_minutes: 30,
                concurrency: 4,
                players: vec![],
                leagues: vec![],
                crawl_per_pass: 0,
                league_refresh_hours: 24,
            },
            storage: config::Storage {
                dir: tmp.clone(),
                memory_limit: "1GB".into(),
                arrival: false,
                compact_lots: 50,
                min_free_gb: 0.0,
            },
            serve: config::Serve {
                addr: "127.0.0.1:0".into(),
            },
            // The real params, so a param added to pinkward.toml needs no change here.
            params: {
                let mut params = config::Config::load(&root.join("pinkward.toml"))
                    .unwrap()
                    .params;
                params.insert("percentile_min_games".to_string(), toml::Value::Integer(1));
                params
            },
        };
        let db = Db(std::sync::Arc::new(std::sync::Mutex::new(
            Connection::open_in_memory().unwrap(),
        )));
        run_once(&cfg, &db, &root.join("transforms"), &root.join("metrics")).unwrap();

        // A pass leaves the flat tables bound to what its models read: bind them to every lot to count them.
        let count = |t: &str| {
            db.with(|c| riot_views(c, &tmp.join("riot"), &list_lots(&tmp.join("riot"))))
                .unwrap();
            scalar_f64(&db, &format!("SELECT count(*)::DOUBLE FROM {t}"))
        };
        assert_eq!(count("stg_matches"), 3.0);
        assert_eq!(
            scalar_f64(
                &db,
                "SELECT count(*)::DOUBLE FROM stg_matches WHERE is_remake"
            ),
            1.0
        );
        assert_eq!(count("stg_participants"), 20.0);
        assert_eq!(count("stg_frames"), 2.0 * 10.0 * 16.0);
        assert_eq!(count("stg_league"), 2.0);
        assert_eq!(count("players"), 2.0);
        assert_eq!(
            scalar_f64(
                &db,
                "SELECT count(*)::DOUBLE FROM stg_matches WHERE patch = '14.24'"
            ),
            3.0
        );
        assert_eq!(
            scalar_f64(
                &db,
                "SELECT league_points::DOUBLE FROM players WHERE puuid = 'puuid-1'"
            ),
            900.0
        );
        assert_eq!(
            scalar_f64(
                &db,
                "SELECT games::DOUBLE FROM players WHERE puuid = 'puuid-1'"
            ),
            2.0
        );
        assert_eq!(
            scalar_f64(&db, "SELECT winrate FROM players WHERE puuid = 'puuid-1'"),
            0.5
        );
        let riot_id: String = db
            .with(|c| {
                Ok(c.query_row(
                    "SELECT riot_id FROM players WHERE puuid = 'puuid-1'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        assert_eq!(riot_id, "Renamed1#EUW");

        // bonus 10 then 20 gold per participant id and minute: diff -750 then -1500 for team 100
        let avg = |m: &str, p: &str| {
            scalar_f64(
                &db,
                &format!(
                    "SELECT avg_value FROM metric_player WHERE metric = '{m}' AND player_id = pw_player_id('{p}')"
                ),
            )
        };
        assert_eq!(avg("gold_diff_15", "puuid-1"), -1125.0);
        assert_eq!(avg("gold_diff_15", "puuid-6"), 1125.0);
        assert_eq!(avg("cs_per_min_10", "puuid-1"), 8.0);
        assert_eq!(avg("kill_participation", "puuid-1"), 3.0 / 15.0);
        assert_eq!(
            count("metric_catalog"),
            metrics::load(&root.join("metrics")).unwrap().len() as f64
        );
        let pct = |p: &str| {
            scalar_f64(&db, &format!("SELECT pc.tenths[list_position((SELECT list(metric ORDER BY metric) FROM metric_catalog), 'gold_diff_15')] / 10
                FROM player_percentiles pc JOIN metric_player mp USING (player_id, role, period_days)
                WHERE mp.metric = 'gold_diff_15' AND mp.player_id = pw_player_id('{p}') ORDER BY mp.period_days LIMIT 1"))
        };
        assert!(
            pct("puuid-1") < 50.0 && pct("puuid-6") > 50.0,
            "{} {}",
            pct("puuid-1"),
            pct("puuid-6")
        );

        let players = db.with(serve::list_players).unwrap();
        assert_eq!(players.as_array().unwrap().len(), 2);
        let first = players
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["puuid"] == "puuid-1")
            .unwrap();
        assert_eq!(first["metrics"]["cs_per_min_10"]["avg"], 8.0);
        let detail = db
            .with(|c| serve::player_detail(c, "puuid-1"))
            .unwrap()
            .unwrap();
        assert_eq!(detail["recent_games"].as_array().unwrap().len(), 2);
        assert_eq!(detail["recent_games"][0]["match_id"], "EUW1_2");
        assert!(db
            .with(|c| serve::player_detail(c, "nobody"))
            .unwrap()
            .is_none());
        assert_eq!(
            db.with(serve::metric_catalog)
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            metrics::load(&root.join("metrics")).unwrap().len()
        );
        // the French texts of the shipped metrics and ratings reach the API
        let cat = db.with(serve::metric_catalog).unwrap();
        let gd = cat
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["metric"] == "gold_diff_15")
            .unwrap();
        assert_eq!(gd["label"], "Gold diff at 15");
        assert_eq!(gd["i18n"]["fr"]["label"], "Écart d'or à 15");
        assert_eq!(gd["i18n"]["fr"]["short"], "GD@15");
        let ratings = db.with(serve::rating_catalog).unwrap();
        let overall = ratings
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["rating"] == "overall")
            .unwrap();
        assert_eq!(overall["i18n"]["fr"]["label"], "Note Pinkward");

        // second pass: nothing new, nothing is duplicated
        run_once(&cfg, &db, &root.join("transforms"), &root.join("metrics")).unwrap();
        assert_eq!(count("stg_frames"), 2.0 * 10.0 * 16.0);
        assert_eq!(count("stg_participants"), 20.0);

        // a later lot holds a new rank entry: the history grows, the latest entry still wins
        let mut lot2 = Batch::default();
        lot2.add(
            "league",
            "puuid-1",
            1_796_100_000_000_000,
            &fixture("league-puuid-1.json"),
        )
        .unwrap();
        lot2.write(&tmp.join("riot"), "2026-12-14", "lot-2.parquet")
            .unwrap();
        run_once(&cfg, &db, &root.join("transforms"), &root.join("metrics")).unwrap();
        assert_eq!(count("riot_league"), 6.0);
        assert_eq!(count("stg_league"), 2.0);
        assert_eq!(count("stg_matches"), 3.0);
        assert_eq!(count("stg_frames"), 2.0 * 10.0 * 16.0);

        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn rank_history_states_and_lp_of_a_game() {
        let tmp = std::env::temp_dir().join(format!("pinkward-lp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        // puuid-1 wins EUW1_1 (ends at 1_765_001_800 s), then loses EUW1_2 (ends at 1_765_101_500 s)
        let (end1, end2) = (1_765_001_800_i64 * 1_000_000, 1_765_101_500_i64 * 1_000_000);
        let min = 60_000_000_i64;
        let entry = |tier: &str, rank: &str, lp: i64, wins: i64, losses: i64| {
            serde_json::json!([{ "queueType": "RANKED_SOLO_5x5", "tier": tier, "rank": rank, "puuid": "puuid-1",
                     "leaguePoints": lp, "wins": wins, "losses": losses }])
            .to_string()
        };
        let mut lot = Batch::default();
        for (kind, key, file) in [
            ("match", "EUW1_1", "match-EUW1_1.json"),
            ("match", "EUW1_2", "match-EUW1_2.json"),
            ("match", "EUW1_3", "match-EUW1_3.json"),
        ] {
            lot.add(kind, key, 1_796_000_000_000_000, &fixture(file))
                .unwrap();
        }
        for (at, body) in [
            (end1 - 60 * min, entry("DIAMOND", "I", 75, 10, 5)),
            (end1 - 30 * min, entry("DIAMOND", "I", 75, 10, 5)),
            // one more game counted, EUW1_1 ended in between: promoted, +25 on the ladder
            (end1 + 10 * min, entry("MASTER", "I", 0, 11, 5)),
            // one more game counted, but EUW1_2 ended 2 minutes before: it may have been counted late, no LP
            (end2 + 2 * min, entry("DIAMOND", "I", 80, 11, 6)),
        ] {
            lot.add("league", "puuid-1", at, &body).unwrap();
        }
        lot.write(&tmp.join("riot"), "2026-12-13", "lot-1.parquet")
            .unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let db = memory_db();
        run_once(
            &test_cfg(&tmp),
            &db,
            &root.join("transforms"),
            &root.join("metrics"),
        )
        .unwrap();
        let rows = db
            .with(|c| {
                let mut st = c.prepare(
                    "SELECT tier || ' ' || ladder || ' ' || (seen_until > collected_at) FROM prof_rank_history ORDER BY collected_at",
                )?;
                let r = st.query_map([], |r| r.get::<_, String>(0))?;
                Ok(r.collect::<Result<Vec<_>, _>>()?)
            })
            .unwrap();
        assert_eq!(
            rows,
            [
                "DIAMOND 2775 true",
                "MASTER 2800 false",
                "DIAMOND 2780 false"
            ]
        );
        assert_eq!(
            scalar_f64(&db, "SELECT count(*)::DOUBLE FROM prof_lp_games"),
            1.0
        );
        assert_eq!(
            scalar_f64(
                &db,
                "SELECT lp_delta::DOUBLE FROM prof_lp_games WHERE match_key = pw_match_key('EUW1_1')"
            ),
            25.0
        );
        std::fs::remove_dir_all(&tmp).ok();
    }

    fn test_cfg(dir: &Path) -> config::Config {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        config::Config {
            platform: "euw1".into(),
            region: "europe".into(),
            collect: config::Collect {
                queue: 420,
                history_days: 14,
                max_share: 0.5,
                lot_size: 100,
                interval_minutes: 30,
                concurrency: 4,
                players: vec![],
                leagues: vec![],
                crawl_per_pass: 0,
                league_refresh_hours: 24,
            },
            storage: config::Storage {
                dir: dir.to_path_buf(),
                memory_limit: "1GB".into(),
                arrival: false,
                compact_lots: 50,
                min_free_gb: 0.0,
            },
            serve: config::Serve {
                addr: "127.0.0.1:0".into(),
            },
            params: {
                let mut params = config::Config::load(&root.join("pinkward.toml"))
                    .unwrap()
                    .params;
                params.insert("percentile_min_games".to_string(), toml::Value::Integer(1));
                params
            },
        }
    }

    fn memory_db() -> Db {
        Db(std::sync::Arc::new(std::sync::Mutex::new(
            Connection::open_in_memory().unwrap(),
        )))
    }

    /// The fixture timelines have no events: add a few of each kind, so that every model has something to compute.
    fn with_events(timeline: &str) -> String {
        let mut v: serde_json::Value = serde_json::from_str(timeline).unwrap();
        let at = |frame: usize, ev: serde_json::Value, v: &mut serde_json::Value| {
            v["info"]["frames"][frame]["events"]
                .as_array_mut()
                .unwrap()
                .push(ev);
        };
        use serde_json::json;
        let events = [
            (
                0,
                json!({"type": "ITEM_PURCHASED", "timestamp": 5000, "participantId": 1, "itemId": 1055}),
            ),
            (
                1,
                json!({"type": "LEVEL_UP", "timestamp": 70000, "participantId": 1, "level": 2}),
            ),
            (
                1,
                json!({"type": "WARD_PLACED", "timestamp": 90000, "creatorId": 3, "wardType": "SIGHT_WARD"}),
            ),
            (
                2,
                json!({"type": "CHAMPION_KILL", "timestamp": 125000, "killerId": 1, "victimId": 6, "assistingParticipantIds": [2, 3], "position": {"x": 5000, "y": 5000}, "bounty": 300, "shutdownBounty": 0}),
            ),
            (
                2,
                json!({"type": "CHAMPION_KILL", "timestamp": 130000, "killerId": 7, "victimId": 2, "assistingParticipantIds": [8], "position": {"x": 5200, "y": 5100}, "bounty": 300, "shutdownBounty": 50}),
            ),
            (
                6,
                json!({"type": "CHAMPION_KILL", "timestamp": 400000, "killerId": 4, "victimId": 9, "position": {"x": 9000, "y": 9000}, "bounty": 300, "shutdownBounty": 0}),
            ),
            (
                8,
                json!({"type": "BUILDING_KILL", "timestamp": 500000, "killerId": 6, "teamId": 100, "assistingParticipantIds": [7], "buildingType": "TOWER_BUILDING", "towerType": "OUTER_TURRET", "laneType": "TOP_LANE", "position": {"x": 981, "y": 10441}}),
            ),
            (
                10,
                json!({"type": "ELITE_MONSTER_KILL", "timestamp": 600000, "killerId": 2, "killerTeamId": 100, "assistingParticipantIds": [1], "monsterType": "DRAGON", "monsterSubType": "FIRE_DRAGON", "position": {"x": 9866, "y": 4414}}),
            ),
        ];
        for (frame, ev) in events {
            at(frame, ev, &mut v);
        }
        v.to_string()
    }

    fn write_lot(dir: &Path, day: &str, name: &str, items: &[(&str, &str, &str)]) {
        let mut lot = Batch::default();
        for (kind, key, file) in items {
            let body = if *kind == "timeline" {
                with_events(&fixture(file))
            } else {
                fixture(file)
            };
            lot.add(kind, key, 1_796_000_000_000_000, &body).unwrap();
        }
        lot.write(&dir.join("riot"), day, name).unwrap();
    }

    /// Row count and order-independent hash of every table the pipeline builds (decimals rounded).
    fn digest(db: &Db, skip: &[&str]) -> BTreeMap<String, (i64, String)> {
        db.with(|c| {
            let mut st = c.prepare(
                "SELECT table_name FROM duckdb_tables() WHERE schema_name = 'main' AND NOT temporary AND table_name NOT LIKE '\\_%' ESCAPE '\\'",
            )?;
            let names: Vec<String> = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            let mut out = BTreeMap::new();
            for t in names.iter().filter(|t| !skip.iter().any(|s| t.starts_with(s))) {
                let mut st = c.prepare(&format!("SELECT column_name, column_type FROM (DESCRIBE {t})"))?;
                let cols: Vec<(String, String)> = st
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<_, _>>()?;
                // `_run` numbers the sorted runs of a table: it follows the passes, not the data
                let row = cols
                    .iter()
                    .filter(|(n, _)| n != "_run")
                    .map(|(n, ty)| {
                        if ty == "DOUBLE" || ty == "FLOAT" {
                            format!("round(\"{n}\", 6)")
                        } else {
                            format!("\"{n}\"")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let v = c.query_row(
                    &format!("SELECT count(*), coalesce(sum(hash(row({row}))::HUGEINT), 0)::VARCHAR FROM {t}"),
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                out.insert(t.clone(), v);
            }
            Ok(out)
        })
        .unwrap()
    }

    #[test]
    fn incremental_passes_give_the_same_tables_as_one_full_pass() {
        incremental_equals_full(false);
    }

    #[test]
    fn incremental_passes_with_arrival_numbers_give_the_same_tables() {
        incremental_equals_full(true);
    }

    fn incremental_equals_full(arrival: bool) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let base =
            std::env::temp_dir().join(format!("pinkward-incr-{arrival}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (one, two) = (base.join("one"), base.join("two"));
        std::fs::create_dir_all(&one).unwrap();
        let first: &[(&str, &str, &str)] = &[
            ("match", "EUW1_1", "match-EUW1_1.json"),
            ("timeline", "EUW1_1", "timeline-EUW1_1.json"),
            ("league", "puuid-1", "league-puuid-1.json"),
            ("account", "puuid-1", "account-puuid-1.json"),
        ];
        let second: &[(&str, &str, &str)] = &[
            ("match", "EUW1_2", "match-EUW1_2.json"),
            ("match", "EUW1_3", "match-EUW1_3.json"),
            ("timeline", "EUW1_2", "timeline-EUW1_2.json"),
        ];
        write_lot(&one, "2026-12-13", "lot-1.parquet", first);

        let db = memory_db();
        let mut cfg = test_cfg(&one);
        cfg.storage.arrival = arrival;
        let (t, m) = (root.join("transforms"), root.join("metrics"));
        run_once(&cfg, &db, &t, &m).unwrap();
        write_lot(&one, "2026-12-14", "lot-2.parquet", second);
        let report = run_pass_report(&cfg, &db, &t, &m).unwrap();
        let outcome = |n: &str| report.iter().find(|(m, _)| m == n).unwrap().1.clone();
        // the second pass only computes the rows of the new lot, all the way down
        for n in [
            "stg_matches",
            "stg_participants",
            "stg_kills",
            "lane_minute",
            "fight_player_game",
            "wp_credit",
        ] {
            assert!(
                matches!(outcome(n), Outcome::Appended(_)),
                "{n}: {:?}",
                outcome(n)
            );
        }
        // the models keyed by player compute the players of the new lot again
        for n in ["players", "prof_main_role", "prof_sessions", "prof_games"] {
            assert!(
                matches!(outcome(n), Outcome::Appended(_)),
                "{n}: {:?}",
                outcome(n)
            );
        }
        // event and minute grain models are views: nothing to write
        for n in [
            "stg_events",
            "stg_frames",
            "fight_kills",
            "fights",
            "lane_minute_diff",
            "wp_states",
        ] {
            assert_eq!(outcome(n), Outcome::View, "{n}");
        }
        let before = digest(&db, &[]);

        // nothing new: nothing moves
        let report = run_pass_report(&cfg, &db, &t, &m).unwrap();
        for (n, o) in &report {
            assert!(
                !matches!(o, Outcome::Full | Outcome::Appended(_)),
                "{n}: {o:?}"
            );
        }
        assert_eq!(digest(&db, &[]), before);
        // ... and the metrics and the ratings are not even looked at
        assert_eq!(last_run(&db, "metrics"), "skipped");
        assert_eq!(last_run(&db, "ratings"), "skipped");

        // the same lots read in one pass
        write_lot(&one, "2026-12-13", "lot-1.parquet", first);
        std::fs::create_dir_all(&two).unwrap();
        write_lot(&two, "2026-12-13", "lot-1.parquet", first);
        write_lot(&two, "2026-12-14", "lot-2.parquet", second);
        let fresh = memory_db();
        run_once(&test_cfg(&two), &fresh, &t, &m).unwrap();
        // the fit and what the metrics rank depend on the order rows come in: only their sizes are compared
        let skip = [
            "wp_model",
            "metric_values",
            "metric_profile",
            "metric_player",
        ];
        assert_eq!(digest(&db, &skip), digest(&fresh, &skip));
        let rows = |db: &Db, t: &str| scalar_f64(db, &format!("SELECT count(*)::DOUBLE FROM {t}"));
        for t in [
            "metric_values",
            "metric_profile",
            "metric_player",
            "wp_model",
        ] {
            assert_eq!(rows(&db, t), rows(&fresh, t), "{t}");
        }
        assert!(rows(&db, "stg_kills") > 0.0);
        // metrics that only read per-game tables ran on the new games only, and give what one pass gives
        let appended = scalar_f64(&db, "SELECT coalesce(max(rows), 0)::DOUBLE FROM _run_stats WHERE model = 'metrics:new_games' AND outcome = 'appended'");
        assert!(appended > 10.0, "{appended}");
        let same = |q: &str| {
            let one = |d: &Db| {
                d.with(|c| Ok(c.query_row(q, [], |r| r.get::<_, String>(0))?))
                    .unwrap()
            };
            assert_eq!(one(&db), one(&fresh), "{q}");
        };
        same("SELECT count(*) || '/' || coalesce(sum(hash(row(metric, player_id, match_key, role, round(value, 6)))::HUGEINT), 0) FROM metric_values WHERE metric NOT LIKE 'wp\\_%' ESCAPE '\\'");
        same("SELECT count(*)::VARCHAR FROM player_games");
        // the averages are computed again for the players of the new games only
        same("SELECT count(*) || '/' || coalesce(sum(hash(row(metric, player_id, role, period_days, games, round(avg_value, 6), round(stddev, 6)))::HUGEINT), 0) FROM metric_player WHERE metric NOT LIKE 'wp\\_%' ESCAPE '\\'");
        // ... and everything ranked from them (the win probability metrics follow a fit that is not refitted on a lot)
        same("SELECT count(*) || '/' || coalesce(sum(hash(row(metric, role, period_days, round(score, 6), below, equal, total))::HUGEINT), 0) FROM metric_reference WHERE metric NOT LIKE 'wp\\_%' ESCAPE '\\'");
        same("SELECT count(*) || '/' || coalesce(sum(hash(row(pc.player_id, pc.role, pc.period_days, n.metric, pc.tenths[n.pos]))::HUGEINT), 0)
              FROM player_percentiles pc, (SELECT metric, row_number() OVER (ORDER BY metric) AS pos FROM metric_catalog) n
              WHERE n.metric NOT LIKE 'wp\\_%' ESCAPE '\\'");
        same("SELECT count(*) || '/' || coalesce(sum(hash(row(player_id, period_days, games, round(winrate, 6), main_role))::HUGEINT), 0) FROM player_period");
        std::fs::remove_dir_all(&base).ok();
    }

    fn last_run(db: &Db, model: &str) -> String {
        db.with(|c| {
            Ok(c.query_row(
                "SELECT outcome FROM _run_stats WHERE model = ? ORDER BY run_at DESC, rowid DESC LIMIT 1",
                [model],
                |r| r.get::<_, String>(0),
            )?)
        })
        .unwrap()
    }

    /// A metric is computed again from scratch when its SQL changes, and only that one.
    #[test]
    fn a_metric_whose_sql_changed_is_rebuilt_alone() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let base = std::env::temp_dir().join(format!("pinkward-metric-sql-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (data, metrics_dir) = (base.join("data"), base.join("metrics"));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&metrics_dir).unwrap();
        for f in ["gold_diff_15.sql", "cs_per_min_10.sql"] {
            std::fs::copy(root.join("metrics").join(f), metrics_dir.join(f)).unwrap();
        }
        write_lot(
            &data,
            "2026-12-13",
            "lot-1.parquet",
            &[
                ("match", "EUW1_1", "match-EUW1_1.json"),
                ("timeline", "EUW1_1", "timeline-EUW1_1.json"),
            ],
        );
        let db = memory_db();
        let cfg = test_cfg(&data);
        let t = root.join("transforms");
        run_once(&cfg, &db, &t, &metrics_dir).unwrap();
        let count = |outcome: &str| {
            scalar_f64(
                &db,
                &format!("SELECT count(*)::DOUBLE FROM _run_stats WHERE model LIKE 'metric:%' AND outcome = '{outcome}'"),
            )
        };
        assert_eq!(count("full"), 2.0);
        run_once(&cfg, &db, &t, &metrics_dir).unwrap();
        assert_eq!(count("full"), 2.0, "nothing changed, nothing rebuilt");
        let path = metrics_dir.join("cs_per_min_10.sql");
        let sql = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{sql}\n-- a new comment\n")).unwrap();
        run_once(&cfg, &db, &t, &metrics_dir).unwrap();
        assert_eq!(count("full"), 3.0);
        assert_eq!(last_run(&db, "metric:cs_per_min_10"), "full");
        std::fs::remove_dir_all(&base).ok();
    }

    /// A chain of models with random values: a row that is not recomputed keeps its value.
    #[test]
    fn a_new_lot_only_computes_its_own_rows_through_views_and_tables() {
        chain(false);
    }

    #[test]
    fn a_new_lot_only_computes_its_own_rows_with_arrival_numbers() {
        chain(true);
    }

    fn chain(arrival: bool) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let base =
            std::env::temp_dir().join(format!("pinkward-chain-{arrival}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let models = base.join("models");
        std::fs::create_dir_all(&models).unwrap();
        for (name, sql) in [
            ("players", "SELECT 'x' AS puuid, 0::BIGINT AS player_id WHERE false"),
            ("a", "-- unique_key: match_id\nSELECT match_id, random() AS r FROM riot_matches"),
            ("b", "-- unique_key: match_id\nSELECT match_id, r, random() AS r2 FROM a"),
            ("c", "-- materialized: view\nSELECT match_id, r2 FROM b"),
            ("d", "-- unique_key: match_id\nSELECT c.match_id, c.r2 + a.r AS s FROM c JOIN a USING (match_id)"),
            ("e", "SELECT count(*) AS n FROM d"),
            ("f", "-- unique_key: match_id\nSELECT a.match_id, e.n FROM a, e"),
        ] {
            std::fs::write(models.join(format!("{name}.sql")), sql).unwrap();
        }
        let dir = base.join("data");
        std::fs::create_dir_all(&dir).unwrap();
        write_lot(
            &dir,
            "2026-12-13",
            "lot-1.parquet",
            &[("match", "EUW1_1", "match-EUW1_1.json")],
        );
        let db = memory_db();
        let mut cfg = test_cfg(&dir);
        cfg.storage.arrival = arrival;
        let metrics = root.join("metrics-none");
        let first = run_pass_report(&cfg, &db, &models, &metrics).unwrap();
        assert!(first
            .iter()
            .all(|(_, o)| matches!(o, Outcome::Full | Outcome::View)));
        let get = |sql: &str| scalar_f64(&db, sql);
        let (r, r2, s) = (
            get("SELECT r FROM a WHERE match_id = 'EUW1_1'"),
            get("SELECT r2 FROM b WHERE match_id = 'EUW1_1'"),
            get("SELECT s FROM d WHERE match_id = 'EUW1_1'"),
        );
        assert_eq!(get("SELECT n::DOUBLE FROM f"), 1.0);

        write_lot(
            &dir,
            "2026-12-14",
            "lot-2.parquet",
            &[("match", "EUW1_2", "match-EUW1_2.json")],
        );
        let report = run_pass_report(&cfg, &db, &models, &metrics).unwrap();
        let outcome = |n: &str| report.iter().find(|(m, _)| m == n).unwrap().1.clone();
        for n in ["a", "b", "d"] {
            assert_eq!(outcome(n), Outcome::Appended(1), "{n}");
        }
        // `e` counts every row of `d`, so `f`, which reads it, is rebuilt in full
        assert_eq!(outcome("e"), Outcome::Full);
        assert_eq!(outcome("f"), Outcome::Full);
        // old rows were not computed again (they would have drawn new random numbers)...
        assert_eq!(get("SELECT r FROM a WHERE match_id = 'EUW1_1'"), r);
        assert_eq!(get("SELECT r2 FROM b WHERE match_id = 'EUW1_1'"), r2);
        assert_eq!(get("SELECT s FROM d WHERE match_id = 'EUW1_1'"), s);
        // ...and the new ones were computed from the new rows of the tables upstream, not from random numbers of their own
        assert_eq!(get("SELECT count(*)::DOUBLE FROM a"), 2.0);
        assert_eq!(
            get("SELECT count(*)::DOUBLE FROM b JOIN a USING (match_id) WHERE a.r = b.r"),
            2.0
        );
        assert_eq!(
            get("SELECT count(*)::DOUBLE FROM d JOIN b USING (match_id) JOIN a USING (match_id) WHERE d.s = b.r2 + a.r"),
            2.0
        );
        assert_eq!(get("SELECT min(n)::DOUBLE FROM f"), 2.0);
        // no temporary object hides a table once the pass is over (with arrival numbers, a view only hides the column)
        assert_eq!(
            get("SELECT count(*)::DOUBLE FROM duckdb_views() WHERE temporary AND view_name IN ('a', 'b', 'd')"),
            if arrival { 3.0 } else { 0.0 }
        );
        if arrival {
            // in arrival order, and numbered by the lot the key came in
            assert_eq!(
                get("SELECT count(DISTINCT _arrival)::DOUBLE FROM memory.main.a"),
                2.0
            );
        }
        let third = run_pass_report(&cfg, &db, &models, &metrics).unwrap();
        assert!(third
            .iter()
            .all(|(_, o)| matches!(o, Outcome::Skipped | Outcome::View)));
        std::fs::remove_dir_all(&base).ok();
    }

    fn pass_ok(cfg: &config::Config, db: &Db) -> Vec<(String, Outcome)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        run_pass_report(
            cfg,
            db,
            &root.join("transforms"),
            &root.join("metrics-none"),
        )
        .unwrap()
    }

    #[test]
    fn compacted_lots_give_the_same_tables_and_keep_the_state() {
        let base = std::env::temp_dir().join(format!("pinkward-compact-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        type Item<'a> = (&'a str, &'a str, &'a str);
        let lots: [(&str, &str, &[Item]); 3] = [
            (
                "lot-20261213T100000000.parquet",
                "2026-12-13",
                &[
                    ("match", "EUW1_1", "match-EUW1_1.json"),
                    ("timeline", "EUW1_1", "timeline-EUW1_1.json"),
                    ("league", "puuid-1", "league-puuid-1.json"),
                ],
            ),
            (
                "lot-20261213T110000000.parquet",
                "2026-12-13",
                &[
                    ("match", "EUW1_2", "match-EUW1_2.json"),
                    ("timeline", "EUW1_2", "timeline-EUW1_2.json"),
                ],
            ),
            (
                "lot-20261214T090000000.parquet",
                "2026-12-14",
                &[("match", "EUW1_3", "match-EUW1_3.json")],
            ),
        ];
        for (name, day, items) in lots {
            write_lot(&base, day, name, items);
        }
        let db = memory_db();
        let mut cfg = test_cfg(&base);
        cfg.storage.arrival = true;
        pass_ok(&cfg, &db);
        let before = digest(&db, &[]);
        let files = |t: &str| {
            let mut v: Vec<String> = list_lots(&base.join("riot"))
                .into_iter()
                .filter(|l| l.starts_with(&format!("{t}/")))
                .collect();
            v.sort();
            v
        };
        assert_eq!(files("riot_matches").len(), 3);

        crate::storage::compact(&cfg, &db, 2).unwrap();
        assert_eq!(
            files("riot_matches"),
            [
                "riot_matches/date=2026-12-13/lot-20261213T100000000+20261213T110000000.parquet",
                "riot_matches/date=2026-12-14/lot-20261214T090000000.parquet"
            ]
        );
        // the league table has only one lot: nothing to merge
        assert_eq!(files("riot_league").len(), 1);

        // nothing is computed again, nothing changes
        let report = pass_ok(&cfg, &db);
        for (n, o) in &report {
            assert!(!matches!(o, Outcome::Appended(_)), "{n}: {o:?}");
        }
        assert!(report.iter().any(|(_, o)| *o == Outcome::Skipped));
        assert_eq!(digest(&db, &[]), before);

        // a lot arriving later is the only one computed
        write_lot(
            &base,
            "2026-12-14",
            "lot-20261214T100000000.parquet",
            &[("match", "EUW1_2", "match-EUW1_2.json")],
        );
        let report = pass_ok(&cfg, &db);
        let outcome = |n: &str| report.iter().find(|(m, _)| m == n).unwrap().1.clone();
        assert_eq!(outcome("stg_matches"), Outcome::Appended(1));

        // a model that had computed only one of two lots blocks the merge
        let db2 = memory_db();
        let base2 = base.join("two");
        std::fs::create_dir_all(&base2).unwrap();
        write_lot(
            &base2,
            "2026-12-13",
            "lot-20261213T100000000.parquet",
            lots[0].2,
        );
        let cfg2 = test_cfg(&base2);
        pass_ok(&cfg2, &db2);
        write_lot(
            &base2,
            "2026-12-13",
            "lot-20261213T110000000.parquet",
            lots[1].2,
        );
        crate::storage::compact(&cfg2, &db2, 2).unwrap();
        assert_eq!(
            list_lots(&base2.join("riot"))
                .iter()
                .filter(|l| l.starts_with("riot_matches/"))
                .count(),
            2
        );
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn deletes_are_skipped_only_for_keys_first_collected_in_these_lots() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE _state_matches(match_id VARCHAR PRIMARY KEY, collected_at TIMESTAMP, lot VARCHAR);
             INSERT INTO _state_matches VALUES ('a', now(), 'lot-2.parquet'), ('b', now(), 'lot-1.parquet');
             CREATE TEMP TABLE _keys_match_id AS SELECT 'a' AS match_id;",
        )
        .unwrap();
        let (l1, l2, merged) = (
            "riot_matches/date=x/lot-1.parquet".to_string(),
            "riot_matches/date=x/lot-2.parquet".to_string(),
            "riot_matches/date=x/lot-1+2.parquet".to_string(),
        );
        assert!(keys_first_seen(&conn, "match_id", &[&l2]).unwrap());
        assert!(!keys_first_seen(&conn, "match_id", &[&l1]).unwrap());
        assert!(!keys_first_seen(&conn, "match_id", &[&merged]).unwrap());
        assert!(!keys_first_seen(&conn, "other", &[&l2]).unwrap());
        conn.execute_batch(
            "CREATE OR REPLACE TEMP TABLE _keys_match_id AS SELECT 'zzz' AS match_id",
        )
        .unwrap();
        assert!(!keys_first_seen(&conn, "match_id", &[&l2]).unwrap());
    }

    #[test]
    fn view_headers_are_checked() {
        let m = |sql: &str| model("x", sql).materialized();
        assert_eq!(m("SELECT 1").unwrap(), Materialized::Table);
        assert_eq!(
            m("-- materialized: view\nSELECT 1").unwrap(),
            Materialized::View
        );
        assert!(m("-- materialized: nope\nSELECT 1").is_err());
        let models = vec![model(
            "v",
            "-- materialized: view\n-- unique_key: match_id\nSELECT 1",
        )];
        assert!(Plan::new(&models, &[0]).is_err());
    }

    #[test]
    fn serve_queries_without_tables_return_empty() {
        let conn = Connection::open_in_memory().unwrap();
        assert_eq!(serve::list_players(&conn).unwrap(), serde_json::json!([]));
        assert_eq!(serve::metric_catalog(&conn).unwrap(), serde_json::json!([]));
        assert!(serve::player_detail(&conn, "x").unwrap().is_none());
    }
}
