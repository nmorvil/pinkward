use crate::{db::Db, transform::strip_sql};
use anyhow::{bail, Context, Result};
use duckdb::{params, Connection};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Instant,
};

#[derive(Debug, Clone, PartialEq)]
pub struct Metric {
    pub name: String,
    pub label: String,
    /// Abbreviated label for tables and charts (`-- short:`, default: the label).
    pub short: String,
    pub description: String,
    /// Other languages, from `-- label.fr:`, `-- short.fr:`, `-- description.fr:` headers. Every field is
    /// already completed with the default text, so a reader never has to fall back.
    pub i18n: BTreeMap<String, Translation>,
    pub direction: Direction,
    pub unit: String,
    pub category: String,
    /// `match`: one row per player and game (`player_id, match_key, role, value`);
    /// `player`: one row per player (`player_id, role, value, games`).
    pub grain: Grain,
    /// Shown as a column of the scouting overview.
    pub featured: bool,
    pub sql: String,
}

/// The texts of a metric in one language.
#[derive(Debug, Clone, PartialEq, Hash)]
pub struct Translation {
    pub label: String,
    pub short: String,
    pub description: String,
}

/// Splits a header key into its text field and language: `label.fr` -> `("label", "fr")`.
fn localized_key(key: &str) -> Option<(&str, &str)> {
    let (field, lang) = key.split_once('.')?;
    let valid = !lang.is_empty() && lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    (["label", "short", "description"].contains(&field) && valid).then_some((field, lang))
}

/// The SQL with the lines that only name the metric (`label`, `short`, `description`, in any language) left out:
/// a translation fixed does not recompute the metric.
fn computed_sql(sql: &str) -> String {
    let mut in_header = true;
    sql.lines()
        .filter(|line| {
            let Some(rest) = line.trim().strip_prefix("--") else {
                in_header = false;
                return true;
            };
            let key = rest.split_once(':').map(|(k, _)| k.trim().to_lowercase());
            !(in_header
                && key.is_some_and(|k| {
                    let field = k.split_once('.').map_or(k.as_str(), |(f, _)| f);
                    ["label", "short", "description"].contains(&field)
                }))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Which way is "good". `None`: the percentile is a position in the distribution, with no judgement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Direction {
    Higher,
    Lower,
    None,
}

impl Direction {
    pub fn as_str(self) -> &'static str {
        match self {
            Direction::Higher => "higher",
            Direction::Lower => "lower",
            Direction::None => "none",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Grain {
    Match,
    Player,
}

impl Grain {
    pub fn as_str(self) -> &'static str {
        match self {
            Grain::Match => "match",
            Grain::Player => "player",
        }
    }
}

pub const CATEGORIES: [&str; 9] = [
    "lane",
    "combat",
    "survival",
    "objectives",
    "vision",
    "economy",
    "profile",
    "impact",
    "other",
];

/// Reads the leading `-- key: value` comment lines of a metric file.
pub fn parse_header(sql: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in sql.lines() {
        let Some(rest) = line.trim().strip_prefix("--") else {
            break;
        };
        if let Some((k, v)) = rest.split_once(':') {
            out.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }
    out
}

fn parse_bool(name: &str, key: &str, v: Option<&String>) -> Result<Option<bool>> {
    Ok(match v.map(|s| s.to_lowercase()).as_deref() {
        None => None,
        Some("true") => Some(true),
        Some("false") => Some(false),
        Some(other) => bail!("metric {name}: {key} must be true or false, got {other:?}"),
    })
}

pub fn parse_metric(name: &str, sql: &str) -> Result<Metric> {
    let h = parse_header(sql);
    // `higher_is_better` (true/false) is still read when `direction` is absent.
    let direction = match h.get("direction").map(|s| s.to_lowercase()).as_deref() {
        Some("higher") => Direction::Higher,
        Some("lower") => Direction::Lower,
        Some("none") => Direction::None,
        Some(other) => {
            bail!("metric {name}: direction must be higher, lower or none, got {other:?}")
        }
        None => match parse_bool(name, "higher_is_better", h.get("higher_is_better"))? {
            Some(false) => Direction::Lower,
            _ => Direction::Higher,
        },
    };
    let featured = parse_bool(name, "featured", h.get("featured"))?.unwrap_or(false);
    let category = h
        .get("category")
        .map(|c| c.to_lowercase())
        .unwrap_or_else(|| "other".into());
    if !CATEGORIES.contains(&category.as_str()) {
        bail!(
            "metric {name}: unknown category {category:?} (expected one of {})",
            CATEGORIES.join(", ")
        );
    }
    let grain = match h.get("grain").map(|s| s.to_lowercase()).as_deref() {
        None | Some("match") => Grain::Match,
        Some("player") => Grain::Player,
        Some(other) => bail!("metric {name}: grain must be match or player, got {other:?}"),
    };
    let label = h.get("label").cloned().unwrap_or_else(|| name.to_string());
    let short = h.get("short").cloned().unwrap_or_else(|| label.clone());
    let description = h.get("description").cloned().unwrap_or_default();
    let langs: BTreeSet<&str> = h
        .keys()
        .filter_map(|k| localized_key(k).map(|(_, lang)| lang))
        .collect();
    let i18n = langs
        .into_iter()
        .map(|lang| {
            let get = |field: &str| h.get(&format!("{field}.{lang}"));
            let tr_label = get("label").cloned().unwrap_or_else(|| label.clone());
            // A translated label stands in for the short form when the metric has no short form of its own.
            let tr_short = get("short").cloned().unwrap_or_else(|| {
                if h.contains_key("short") {
                    short.clone()
                } else {
                    tr_label.clone()
                }
            });
            let tr = Translation {
                label: tr_label,
                short: tr_short,
                description: get("description")
                    .cloned()
                    .unwrap_or_else(|| description.clone()),
            };
            (lang.to_string(), tr)
        })
        .collect();
    Ok(Metric {
        name: name.to_string(),
        short,
        label,
        description,
        i18n,
        direction,
        unit: h.get("unit").cloned().unwrap_or_default(),
        category,
        grain,
        featured,
        sql: sql.to_string(),
    })
}

pub fn load(dir: &Path) -> Result<Vec<Metric>> {
    if !dir.is_dir() {
        return Ok(vec![]);
    }
    let mut files: Vec<_> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "sql"))
        .collect();
    files.sort();
    files
        .iter()
        .map(|p| {
            let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            let sql =
                std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
            parse_metric(name, &sql).with_context(|| p.display().to_string())
        })
        .collect()
}

fn lit(s: &str) -> String {
    s.replace('\'', "''")
}

fn count(conn: &Connection, table: &str) -> Result<i64> {
    Ok(conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?)
}

/// Wraps a metric's SELECT, dropping rows without a value.
fn wrap(m: &Metric, cols: &str) -> String {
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
fn periods(conn: &Connection) -> Result<Vec<u32>> {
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

/// What a metric reads, worked out by the transform engine from its SQL (see `Stage`).
#[derive(Debug, Clone, Default)]
pub struct Deps {
    /// Incremental tables it reads (through views too) and their key column.
    pub incremental: Vec<(String, String)>,
    /// The other tables it reads: complete tables and fitted models.
    pub complete: Vec<String>,
    /// SQL of the views it reads: a change of a view is a change of the metric.
    pub views: Vec<String>,
    /// Reads a flat `riot_*` table directly: nothing can tell which games it depends on.
    pub raw: bool,
}

/// What the transform engine tells the metrics stage, so that it computes only what changed.
pub struct Stage<'a> {
    /// One entry per metric, in the order of the metrics.
    pub deps: &'a [Deps],
    /// The `[params]` as the engine saw them: a change rebuilds every metric.
    pub params: String,
    /// Name of the main database, to read a table that a temporary view of the same name hides.
    pub db_name: String,
    /// Incremental tables carry `_arrival` (`[storage] arrival`).
    pub arrival: bool,
}

/// One unit of work of a pass, for the history (`_run_stats`).
#[derive(Debug, Clone)]
pub struct Run {
    pub model: String,
    pub outcome: &'static str,
    pub ms: f64,
    pub rows: Option<i64>,
}

/// What the stage did.
#[derive(Debug, Default)]
pub struct StageOut {
    pub runs: Vec<Run>,
    /// Anything the ratings read was rebuilt.
    pub changed: bool,
}

fn hash_of<T: std::hash::Hash>(v: T) -> String {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// Key-value state of the stage (`_state_metrics`): what each metric was last computed from.
pub(crate) fn state_table(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS _state_metrics(key VARCHAR PRIMARY KEY, value VARCHAR)",
    )?;
    Ok(())
}

pub(crate) fn state_read(conn: &Connection) -> BTreeMap<String, String> {
    // A failed query would abort the transaction it runs in: the table is looked for first.
    if !exists(conn, "_state_metrics") {
        return BTreeMap::new();
    }
    let read = || -> Result<BTreeMap<String, String>> {
        let mut stmt = conn.prepare("SELECT key, value FROM _state_metrics")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    };
    read().unwrap_or_default()
}

/// Writes several keys in one statement.
pub(crate) fn state_write_all(conn: &Connection, kv: &[(String, String)]) -> Result<()> {
    if kv.is_empty() {
        return Ok(());
    }
    let values: Vec<String> = kv
        .iter()
        .map(|(k, v)| format!("('{}', '{}')", lit(k), lit(v)))
        .collect();
    conn.execute_batch(&format!(
        "INSERT OR REPLACE INTO _state_metrics VALUES {}",
        values.join(", ")
    ))?;
    Ok(())
}

pub(crate) fn state_write(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO _state_metrics VALUES (?, ?)",
        params![key, value],
    )?;
    Ok(())
}

/// `(generation, version)` of every model: the generation moves when its table was rebuilt, the version at every
/// change (a rebuild or new rows). Written by the transform engine (`_state_gen`).
fn model_versions(conn: &Connection) -> BTreeMap<String, (i64, i64)> {
    let read = || -> Result<BTreeMap<String, (i64, i64)>> {
        let mut stmt = conn.prepare("SELECT model, gen, ver FROM _state_gen")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?))))?;
        Ok(rows.collect::<Result<_, _>>()?)
    };
    read().unwrap_or_default()
}

fn exists(conn: &Connection, name: &str) -> bool {
    crate::transform::table_exists(conn, name).unwrap_or(false)
}

/// A table of the main database with that column.
fn has_column(conn: &Connection, table: &str, col: &str) -> bool {
    exists(conn, table)
        && conn
            .query_row(
                "SELECT count(*) FROM duckdb_columns() WHERE table_name = ? AND column_name = ? AND schema_name = 'main' AND database_name = current_database()",
                [table, col],
                |r| r.get::<_, i64>(0),
            )
            .is_ok_and(|n| n > 0)
}

/// What a metric is computed from: its SQL, the views and tables it reads and the params. It follows the generation
/// (rebuilds) of the tables whose new rows it can compute alone: a match-grain metric those keyed by game, a
/// player-grain one those keyed by player. Any change of another incremental table (its version) changes it.
fn metric_sig(
    m: &Metric,
    d: &Deps,
    params: &str,
    versions: &BTreeMap<String, (i64, i64)>,
) -> String {
    let get = |t: &String| versions.get(t).copied().unwrap_or((0, 0));
    let tables: Vec<(&String, i64)> = d
        .incremental
        .iter()
        .map(|(t, k)| (t, if follows(m, k) { get(t).0 } else { get(t).1 }))
        .chain(d.complete.iter().map(|t| (t, get(t).0)))
        .collect();
    hash_of((computed_sql(&m.sql), &d.views, params, tables))
}

/// Can the metric compute the new rows of an incremental table keyed by `key` on its own: a match-grain metric
/// those of new games, a player-grain metric those of the players a model keyed by player computed again.
fn follows(m: &Metric, key: &str) -> bool {
    match m.grain {
        Grain::Match => key == "match_key",
        Grain::Player => key == "player_id",
    }
}

enum How {
    /// Up to date.
    Keep,
    /// Computed for the games that are new to the metrics only.
    New,
    /// A player-grain metric computed for the players whose rows moved in the tables it reads (`_state_moved_*`).
    Players,
    /// Computed again for every game.
    Full,
}

/// Games computed in one query when the match-grain metrics are computed from scratch.
const METRIC_CHUNK_GAMES: i64 = 100_000;

/// Ranges of arrival numbers (inclusive) of about `METRIC_CHUNK_GAMES` games each, in arrival order.
fn arrival_ranges(conn: &Connection, st: &Stage) -> Result<Vec<(i64, i64)>> {
    let db = st.db_name.replace('"', "\"\"");
    let mut stmt = conn.prepare(&format!(
        "SELECT _arrival, count(DISTINCT match_key) FROM \"{db}\".main.stg_participants GROUP BY 1 ORDER BY 1"
    ))?;
    let lots = stmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out: Vec<(i64, i64)> = vec![];
    let mut games = 0;
    for (a, n) in lots {
        match out.last_mut() {
            Some(last) if games + n <= METRIC_CHUNK_GAMES => {
                last.1 = a;
                games += n;
            }
            _ => {
                out.push((a, a));
                games = n;
            }
        }
    }
    Ok(out)
}

/// Mask of an incremental table: only the rows of the new games, through the same name (a temporary view).
struct Masks<'a> {
    stage: &'a Stage<'a>,
    names: Vec<String>,
}

impl Masks<'_> {
    /// Masks these tables. With arrival numbers, the arrival numbers of the new games in every table are read in one
    /// query.
    fn set(&mut self, conn: &Connection, names: &[&str]) -> Result<()> {
        let db = self.stage.db_name.replace('"', "\"\"");
        let by_key = "match_key IN (SELECT match_key FROM _metric_new)";
        // A game's rows carry, in every table keyed by game, the arrival number of the lot it came in: the numbers
        // of the new games are read once, from the table of games. Reading them from each table scanned the keys of
        // every one (440 million rows for `stg_items`): 1.4 s at 1,000,000 games.
        let mut arrivals: Vec<String> = vec![];
        if self.stage.arrival && !names.is_empty() {
            let mut stmt = conn.prepare(&format!(
                "SELECT DISTINCT _arrival FROM \"{db}\".main.stg_participants WHERE {by_key}"
            ))?;
            for a in stmt.query_map([], |r| r.get::<_, i64>(0))? {
                arrivals.push(a?.to_string());
            }
        }
        for &name in names {
            let sql = if self.stage.arrival {
                // The rows that came with the same lots as the new games: a range of the table.
                match Some(&arrivals).filter(|l| !l.is_empty()) {
                    None => format!("SELECT * EXCLUDE (_arrival) FROM \"{db}\".main.{name} WHERE false"),
                    Some(list) if list.len() > 1000 => {
                        format!("SELECT * EXCLUDE (_arrival) FROM \"{db}\".main.{name} WHERE {by_key}")
                    }
                    Some(list) => format!(
                        "SELECT * EXCLUDE (_arrival) FROM \"{db}\".main.{name} WHERE _arrival IN ({})",
                        list.join(", ")
                    ),
                }
            } else {
                format!("SELECT * FROM \"{db}\".main.{name} WHERE {by_key}")
            };
            conn.execute_batch(&format!("CREATE OR REPLACE TEMP VIEW {name} AS {sql}"))?;
            self.names.push(name.to_string());
        }
        Ok(())
    }

    /// Back to what the transform engine leaves: the table, without its `_arrival` column.
    fn clear(&mut self, conn: &Connection) {
        let db = self.stage.db_name.replace('"', "\"\"");
        for name in self.names.drain(..) {
            let _ = conn.execute_batch(&format!("DROP VIEW IF EXISTS temp.main.{name}"));
            if self.stage.arrival {
                let _ = conn.execute_batch(&format!(
                    "CREATE OR REPLACE TEMP VIEW {name} AS SELECT * EXCLUDE (_arrival) FROM \"{db}\".main.{name}"
                ));
            }
        }
    }
}

const OUTPUTS: [&str; 10] = [
    "metric_catalog",
    "player_games",
    "metric_values",
    "metric_profile",
    "metric_reference",
    "metric_player",
    "player_champion_metric",
    "player_percentiles",
    "player_period",
    "metric_periods",
];

/// Builds the metrics with nothing remembered: everything from scratch (the engine and API tests).
#[cfg(test)]
pub fn build(db: &Db, metrics: &[Metric]) -> Result<()> {
    build_stage(db, metrics, None, &BTreeSet::new())?;
    // Without the ratings stage, the list of players has no rating.
    db.with(|c| player_list(c, NO_SCORES))
}

/// The scores of `player_list` when there is no rating.
pub const NO_SCORES: &str =
    "SELECT NULL::BIGINT, NULL::VARCHAR, NULL::INTEGER, NULL::DOUBLE[] WHERE false";

/// `build`, with the metrics of these ratings averaged per champion.
#[cfg(test)]
pub fn build_rated(db: &Db, metrics: &[Metric], ratings: &[crate::ratings::Rating]) -> Result<()> {
    build_stage(db, metrics, None, &crate::ratings::weighted(ratings)).map(|_| ())
}

/// Builds metric_catalog, player_games, metric_values (match grain: every player of every collected
/// match), metric_profile (player grain), then for every period of
/// `periods_days`: metric_reference (the distribution each player is ranked in), metric_player
/// (average, regularity and percentile of every player of `players`), player_period (games, win
/// rate and main role in the period) and metric_periods.
/// A player's average (or profile value) is ranked among those of every player with at least
/// `percentile_min_games` games in that role and period.
///
/// With a `stage` (a pass of the engine) nothing is computed again when nothing it reads changed and the day is the
/// same, and a match-grain metric only runs on the games that are new to it, unless its SQL, the params or a table
/// it reads that is rebuilt (not just extended) changed. The averages, percentiles and references are always
/// recomputed from `metric_values`, which is cheap: the SELECT of a metric is not.
///
/// `rated`: the metrics the ratings weigh, averaged per champion with the featured ones.
pub fn build_stage(
    db: &Db,
    metrics: &[Metric],
    stage: Option<&Stage>,
    rated: &BTreeSet<String>,
) -> Result<StageOut> {
    db.with(|conn| {
        let started = Instant::now();
        let mut out = StageOut::default();
        let periods = periods(conn)?;
        let longest = *periods.last().expect("at least one period");
        if let Some(st) = stage {
            state_table(conn)?;
            debug_assert_eq!(st.deps.len(), metrics.len());
        }
        // A lab with no metric (or a test of the transform engine alone) has only a catalog to build.
        let state = if stage.is_some() { state_read(conn) } else { BTreeMap::new() };
        let versions = if stage.is_some() { model_versions(conn) } else { BTreeMap::new() };
        let default_deps = Deps { raw: true, ..Deps::default() };
        let deps = |i: usize| stage.map_or(&default_deps, |s| &s.deps[i]);
        let params = stage.map(|s| s.params.as_str()).unwrap_or_default();

        let sigs: Vec<String> =
            (0..metrics.len()).map(|i| metric_sig(&metrics[i], deps(i), params, &versions)).collect();
        let outputs_exist = metrics.is_empty() || OUTPUTS.iter().all(|t| exists(conn, t));
        // Tables of an earlier version, keyed by Riot's strings, are rebuilt from scratch.
        let have_state = stage.is_some()
            && has_column(conn, "metric_values", "match_key")
            && has_column(conn, "_metric_done", "match_key");
        let today: String =
            conn.query_row("SELECT strftime(get_current_timestamp(), '%Y-%m-%d')", [], |r| r.get(0))?;
        let ver = |t: &str| versions.get(t).map_or(0, |v| v.1);
        let vars: Option<String> = conn.query_row(
            "SELECT CAST(getvariable('periods_days') AS VARCHAR) || '/' || CAST(getvariable('percentile_min_games') AS VARCHAR)",
            [],
            |r| r.get(0),
        )?;
        // What the catalog says about the metrics: the texts are not part of a metric's own signature.
        let catalog_sig = hash_of(
            metrics
                .iter()
                .map(|m| (&m.name, &m.label, &m.short, &m.description, &m.i18n, m.direction.as_str(), &m.unit, &m.category, m.grain.as_str(), m.featured))
                .collect::<Vec<_>>(),
        );
        // The match metrics averaged per champion: the featured ones (the player sheet) and those a rating weighs.
        let champion_list: Vec<String> = metrics
            .iter()
            .filter(|m| m.grain == Grain::Match && (m.featured || rated.contains(&m.name)))
            .map(|m| m.name.clone())
            .collect();
        let pcm_sig = hash_of(&champion_list);
        let stage_sig = hash_of((&sigs, &catalog_sig, ver("stg_participants"), ver("players"), &vars, &today, &pcm_sig));
        // The games new to the stage, read once: `_metric_done` is extended by each pass, not rebuilt from every game.
        let new_matches: i64 = if have_state && !metrics.is_empty() {
            conn.execute_batch(
                "CREATE OR REPLACE TEMP TABLE _metric_new AS
                 SELECT DISTINCT match_key FROM stg_participants WHERE match_key IS NOT NULL AND match_key NOT IN (SELECT match_key FROM _metric_done)",
            )?;
            count(conn, "_metric_new")?
        } else {
            0
        };
        let known = |i: usize| state.get(&format!("metric:{}", metrics[i].name)) == Some(&sigs[i]);
        // The tables keyed by player whose players moved since the stage last read them.
        let moved_tables: BTreeSet<String> = if have_state && exists(conn, "_state_moved_player_id") {
            let mut stmt = conn.prepare("SELECT DISTINCT model FROM _state_moved_player_id")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<_, _>>()?
        } else {
            BTreeSet::new()
        };
        let how: Vec<How> = (0..metrics.len())
            .map(|i| {
                let m = &metrics[i];
                let d = deps(i);
                if !have_state || !outputs_exist || !known(i) {
                    How::Full
                } else if m.grain == Grain::Player {
                    // Every table it reads is either unchanged or keyed by player (`metric_sig`).
                    if d.raw && new_matches > 0 {
                        How::Full
                    } else if d.incremental.iter().any(|(t, _)| moved_tables.contains(t)) {
                        How::Players
                    } else {
                        How::Keep
                    }
                } else if new_matches == 0 {
                    How::Keep
                } else if d.raw
                    || d.incremental.is_empty()
                    || d.incremental.iter().any(|(_, k)| k != "match_key")
                {
                    How::Full
                } else {
                    How::New
                }
            })
            .collect();
        if stage.is_some()
            && outputs_exist
            && new_matches == 0
            && how.iter().all(|h| matches!(h, How::Keep))
            && state.get("stage") == Some(&stage_sig)
        {
            conn.execute_batch("DROP TABLE IF EXISTS _metric_new")?;
            println!("  metrics: up to date");
            out.runs.push(Run { model: "metrics".into(), outcome: "skipped", ms: started.elapsed().as_secs_f64() * 1000.0, rows: None });
            return Ok(out);
        }
        out.changed = true;
        crate::transform::mark("metrics: state");

        // The whole stage is one transaction: one commit, and the API sees every table change at once.
        let res = crate::db::transaction(conn, || -> Result<Vec<Run>> {
            let t = Instant::now();
            // Written again only when a header changed: an unchanged table is not one more to checkpoint.
            let rows_sig = &catalog_sig;
            if state.get("catalog_rows") != Some(rows_sig)
                || !exists(conn, "metric_catalog")
                || !exists(conn, "metric_i18n")
            {
                conn.execute_batch(
                    "CREATE OR REPLACE TABLE metric_catalog(metric VARCHAR, label VARCHAR, short VARCHAR, description VARCHAR, direction VARCHAR, unit VARCHAR, category VARCHAR, grain VARCHAR, featured BOOLEAN)",
                )?;
                let mut app = conn.appender("metric_catalog")?;
                for m in metrics {
                    app.append_row(params![m.name, m.label, m.short, m.description, m.direction.as_str(), m.unit, m.category, m.grain.as_str(), m.featured])?;
                }
                app.flush()?;
                conn.execute_batch(
                    "CREATE OR REPLACE TABLE metric_i18n(metric VARCHAR, lang VARCHAR, label VARCHAR, short VARCHAR, description VARCHAR)",
                )?;
                let mut app = conn.appender("metric_i18n")?;
                for m in metrics {
                    for (lang, tr) in &m.i18n {
                        app.append_row(params![m.name, lang, tr.label, tr.short, tr.description])?;
                    }
                }
                app.flush()?;
                if stage.is_some() {
                    state_write(conn, "catalog_rows", rows_sig)?;
                }
            }
            println!("  metric_catalog: {} rows ({:.1?})", count(conn, "metric_catalog")?, t.elapsed());
            if metrics.is_empty() {
                return Ok(vec![]);
            }
            let all_new = !have_state || !outputs_exist;
            if all_new || !have_state {
                conn.execute_batch(
                    "CREATE OR REPLACE TEMP TABLE _metric_new AS
                     SELECT DISTINCT match_key FROM stg_participants WHERE match_key IS NOT NULL",
                )?;
            }

            // Tables read one player at a time by the API are written sorted by player: their zone maps
            // then let a lookup skip almost every row group. A game never changes once collected: the games that
            // are new are appended, unless `stg_participants` was rebuilt.
            let t = Instant::now();
            let games_gen = versions.get("stg_participants").map_or(0, |v| v.0).to_string();
            let games_sql = "SELECT player_id, match_key, puuid, match_id, team_id, game_start, champion_id, champion_name, role, win, kills, deaths, assists, riot_id
                 FROM stg_participants";
            if all_new || state.get("player_games_gen") != Some(&games_gen) || !has_column(conn, "player_games", "player_id") {
                conn.execute_batch(&format!("CREATE OR REPLACE TABLE player_games AS {games_sql} ORDER BY player_id, game_start DESC"))
                    .context("building player_games")?;
            } else {
                conn.execute_batch(&format!(
                    "INSERT INTO player_games {games_sql} WHERE match_key IN (SELECT match_key FROM _metric_new) ORDER BY player_id, game_start DESC"
                ))
                .context("adding to player_games")?;
            }
            println!("  player_games: {} rows ({:.1?})", count(conn, "player_games")?, t.elapsed());

            let t = Instant::now();
            let mut runs = vec![];
            if all_new {
                conn.execute_batch(
                    "CREATE OR REPLACE TABLE metric_values(metric VARCHAR, player_id BIGINT, match_key BIGINT, role VARCHAR, value DOUBLE, _run BIGINT);
                     CREATE OR REPLACE TABLE metric_profile(metric VARCHAR, player_id BIGINT, role VARCHAR, value DOUBLE, games BIGINT);",
                )?;
            }
            // Metrics computed in full can give hundreds of millions of rows: a table of the database is compressed, a
            // temporary one is not (and spills whole to the temporary directory).
            let full_rows = (0..metrics.len())
                .filter(|&i| matches!(how[i], How::Full) && metrics[i].grain == Grain::Match)
                .count() as i64
                * count(conn, "player_games")?;
            let batch_kind = if full_rows > PLAYER_CHUNK_ROWS { "" } else { "TEMP " };
            conn.execute_batch(&format!(
                "DROP TABLE IF EXISTS _mv_batch; CREATE {batch_kind}TABLE _mv_batch(metric VARCHAR, player_id BIGINT, match_key BIGINT, role VARCHAR, value DOUBLE);
                 CREATE OR REPLACE TEMP TABLE _mp_batch(metric VARCHAR, player_id BIGINT, role VARCHAR, value DOUBLE, games BIGINT);"
            ))?;
            let compute = |i: usize| -> Result<Run> {
                let m = &metrics[i];
                let t = Instant::now();
                let (table, cols) = match m.grain {
                    Grain::Match => ("_mv_batch", "player_id, match_key, role, CAST(value AS DOUBLE) AS value"),
                    Grain::Player => ("_mp_batch", "player_id, role, CAST(value AS DOUBLE) AS value, CAST(games AS BIGINT) AS games"),
                };
                let n = conn
                    .execute(&format!("INSERT INTO {table} {} ORDER BY player_id", wrap(m, cols)), [])
                    .with_context(|| format!("metric {} failed", m.name))?;
                Ok(Run {
                    model: format!("metric:{}", m.name),
                    outcome: "full",
                    ms: t.elapsed().as_secs_f64() * 1000.0,
                    rows: Some(n as i64),
                })
            };
            // The games that are new: the incremental tables they read show their rows only.
            if let Some(st) = stage {
                let mut masks = Masks { stage: st, names: vec![] };
                let mut tables: BTreeSet<&str> = BTreeSet::new();
                for i in (0..metrics.len()).filter(|&i| matches!(how[i], How::New)) {
                    tables.extend(deps(i).incremental.iter().map(|(t, _)| t.as_str()));
                }
                let mut r = masks.set(conn, &tables.iter().copied().collect::<Vec<_>>());
                crate::transform::mark("metrics: new games masked");
                // One INSERT for all of them: on a hundred games, a metric is as much planning and scheduling as
                // work, and one query plans once (66 metrics: 1 s one by one, 0.25 s together).
                let new: Vec<usize> = (0..metrics.len()).filter(|&i| matches!(how[i], How::New)).collect();
                if r.is_ok() && !new.is_empty() {
                    let t = Instant::now();
                    let parts: Vec<String> = new
                        .iter()
                        .map(|&i| wrap(&metrics[i], "player_id, match_key, role, CAST(value AS DOUBLE) AS value"))
                        .collect();
                    r = conn
                        .execute(
                            &format!(
                                "INSERT INTO _mv_batch SELECT * FROM (\n{}\n) WHERE match_key IN (SELECT match_key FROM _metric_new)",
                                parts.join("\nUNION ALL\n")
                            ),
                            [],
                        )
                        .map_err(|e| culprit(conn, metrics, &new, e))
                        .map(|n| {
                            runs.push(Run {
                                model: "metrics:new_games".into(),
                                outcome: "appended",
                                ms: t.elapsed().as_secs_f64() * 1000.0,
                                rows: Some(n as i64),
                            })
                        });
                }
                masks.clear(conn);
                r?;
                crate::transform::mark("metrics: new games computed");
            }
            // Player-grain metrics on the players that moved in the tables keyed by player they read: those tables
            // show the rows of these players only.
            let players: Vec<usize> = (0..metrics.len()).filter(|&i| matches!(how[i], How::Players)).collect();
            if let (Some(st), false) = (stage, players.is_empty()) {
                let tables: BTreeSet<&str> = players
                    .iter()
                    .flat_map(|&i| deps(i).incremental.iter().filter(|(_, k)| k == "player_id").map(|(t, _)| t.as_str()))
                    .collect();
                let list = tables.iter().map(|t| format!("'{}'", lit(t))).collect::<Vec<_>>().join(", ");
                conn.execute_batch(&format!(
                    "CREATE OR REPLACE TEMP TABLE _metric_moved AS SELECT DISTINCT player_id FROM _state_moved_player_id WHERE model IN ({list})"
                ))?;
                let db = st.db_name.replace('"', "\"\"");
                let t = Instant::now();
                let mut r = Ok(());
                for name in &tables {
                    r = conn.execute_batch(&format!(
                        "CREATE OR REPLACE TEMP VIEW {name} AS SELECT * FROM \"{db}\".main.{name} WHERE player_id IN (SELECT player_id FROM _metric_moved)"
                    ));
                    if r.is_err() {
                        break;
                    }
                }
                let cols = "player_id, role, CAST(value AS DOUBLE) AS value, CAST(games AS BIGINT) AS games";
                let res = r.map_err(anyhow::Error::from).and_then(|_| {
                    let parts: Vec<String> = players.iter().map(|&i| wrap(&metrics[i], cols)).collect();
                    conn.execute(
                        &format!(
                            "INSERT INTO _mp_batch SELECT * FROM (\n{}\n) WHERE player_id IN (SELECT player_id FROM _metric_moved)",
                            parts.join("\nUNION ALL\n")
                        ),
                        [],
                    )
                    .with_context(|| format!("one of {} player-grain metrics failed", players.len()))
                });
                for name in &tables {
                    let _ = conn.execute_batch(&format!("DROP VIEW IF EXISTS temp.main.{name}"));
                }
                runs.push(Run {
                    model: "metrics:moved_players".into(),
                    outcome: "appended",
                    ms: t.elapsed().as_secs_f64() * 1000.0,
                    rows: Some(res? as i64),
                });
                let names = players.iter().map(|&i| format!("'{}'", lit(&metrics[i].name))).collect::<Vec<_>>().join(", ");
                conn.execute_batch(&format!(
                    "DELETE FROM metric_profile WHERE metric IN ({names}) AND player_id IN (SELECT player_id FROM _metric_moved)"
                ))?;
            }
            // A match-grain metric that only reads tables keyed by game is computed from scratch like a series of
            // passes, about `METRIC_CHUNK_GAMES` games at a time in arrival order: one query over every game ran out
            // of memory at 1,000,000 games.
            let by_games = |i: usize| {
                let d = deps(i);
                metrics[i].grain == Grain::Match
                    && !d.raw
                    && !d.incremental.is_empty()
                    && d.incremental.iter().all(|(_, k)| k == "match_key")
            };
            let full_ids: Vec<usize> = (0..metrics.len()).filter(|&i| matches!(how[i], How::Full)).collect();
            let ranges = match stage {
                // No table of games with arrival numbers (a lab without `stg_participants`): one query each.
                Some(st) if st.arrival && full_ids.iter().any(|&i| by_games(i)) => {
                    arrival_ranges(conn, st).unwrap_or_default()
                }
                _ => vec![],
            };
            let (in_chunks, at_once): (Vec<usize>, Vec<usize>) =
                full_ids.iter().partition(|&&i| ranges.len() > 1 && by_games(i));
            for &i in &at_once {
                runs.push(compute(i)?);
            }
            if let (Some(st), false) = (stage, in_chunks.is_empty()) {
                let db = st.db_name.replace('"', "\"\"");
                let tables: BTreeSet<&str> =
                    in_chunks.iter().flat_map(|&i| deps(i).incremental.iter().map(|(t, _)| t.as_str())).collect();
                let mut ms = vec![0.0; metrics.len()];
                let mut rows = vec![0i64; metrics.len()];
                for &(lo, hi) in &ranges {
                    let mut masks = Masks { stage: st, names: vec![] };
                    let range = format!("_arrival BETWEEN {lo} AND {hi}");
                    let mut r = conn
                        .execute_batch(&format!(
                            "CREATE OR REPLACE TEMP TABLE _metric_chunk AS SELECT DISTINCT match_key FROM \"{db}\".main.stg_participants WHERE {range}"
                        ))
                        .map_err(anyhow::Error::from);
                    for &name in &tables {
                        if r.is_ok() {
                            r = conn
                                .execute_batch(&format!(
                                    "CREATE OR REPLACE TEMP VIEW {name} AS SELECT * EXCLUDE (_arrival) FROM \"{db}\".main.{name} WHERE {range}"
                                ))
                                .map_err(anyhow::Error::from);
                            masks.names.push(name.to_string());
                        }
                    }
                    // Each metric's rows of the chunk are written sorted by player: the batch is then a series of
                    // sorted segments, and the zone maps let each range of players written to `metric_values` skip
                    // most of it (every range read the whole batch: 350 s of 41 scans of 611 million rows at
                    // 1,000,000 games).
                    for &i in &in_chunks {
                        if r.is_err() {
                            break;
                        }
                        let t = Instant::now();
                        r = conn
                            .execute(
                                &format!(
                                    "INSERT INTO _mv_batch SELECT * FROM ({}) WHERE match_key IN (SELECT match_key FROM _metric_chunk) ORDER BY player_id",
                                    wrap(&metrics[i], "player_id, match_key, role, CAST(value AS DOUBLE) AS value")
                                ),
                                [],
                            )
                            .map(|n| rows[i] += n as i64)
                            .with_context(|| format!("metric {} failed", metrics[i].name));
                        ms[i] += t.elapsed().as_secs_f64() * 1000.0;
                    }
                    masks.clear(conn);
                    r?;
                }
                conn.execute_batch("DROP TABLE IF EXISTS _metric_chunk")?;
                for &i in &in_chunks {
                    runs.push(Run { model: format!("metric:{}", metrics[i].name), outcome: "full", ms: ms[i], rows: Some(rows[i]) });
                }
            }
            crate::transform::mark("metrics: full computed");
            let full: Vec<String> = (0..metrics.len())
                .filter(|&i| matches!(how[i], How::Full))
                .map(|i| format!("'{}'", lit(&metrics[i].name)))
                .collect();
            let full_match: Vec<String> = (0..metrics.len())
                .filter(|&i| matches!(how[i], How::Full) && metrics[i].grain == Grain::Match)
                .map(|i| format!("'{}'", lit(&metrics[i].name)))
                .collect();
            // Metrics that are gone from the catalog leave nothing behind.
            let catalog_sig = hash_of(metrics.iter().map(|m| &m.name).collect::<Vec<_>>());
            if !all_new && state.get("catalog") != Some(&catalog_sig) {
                conn.execute_batch(
                    "DELETE FROM metric_values WHERE metric NOT IN (SELECT metric FROM metric_catalog);
                     DELETE FROM metric_profile WHERE metric NOT IN (SELECT metric FROM metric_catalog);",
                )?;
            }
            if !full.is_empty() && !all_new {
                conn.execute_batch(&format!("DELETE FROM metric_profile WHERE metric IN ({});", full.join(", ")))?;
            }
            if !full_match.is_empty() && !all_new {
                conn.execute_batch(&format!("DELETE FROM metric_values WHERE metric IN ({});", full_match.join(", ")))?;
            }
            // Written sorted by player, in runs (`Runs`): the zone maps then let the API read one player's rows
            // without scanning the table.
            let mut mv_runs = Runs::load(conn, &state, "metric_values", "player_id, metric")?;
            if all_new {
                mv_runs.list.clear();
            }
            let batch = count(conn, "_mv_batch")?;
            mv_runs.append(conn, "SELECT * FROM _mv_batch", batch).context("adding to metric_values")?;
            conn.execute_batch("INSERT INTO metric_profile SELECT * FROM _mp_batch")?;
            conn.execute_batch("DROP TABLE _mv_batch; DROP TABLE _mp_batch;")?;
            crate::transform::mark("metrics: inserted");
            let n_new = how.iter().filter(|h| matches!(h, How::New)).count();
            println!(
                "  metric_values: {} rows ({:.1?}; {} metrics from scratch, {} on {} new games, {} left as they were)",
                count(conn, "metric_values")?,
                t.elapsed(),
                full.len(),
                n_new,
                new_matches,
                metrics.len() - full.len() - n_new
            );
            println!("  metric_profile: {} rows", count(conn, "metric_profile")?);

            // The averages of a player only move with their games: unless a metric or a param changed, only the
            // players of the new games, and those with a game that left a period since the last pass, are
            // computed again. Everything ranked (references, percentiles) is computed again from the averages.
            // (The formula of the score is part of it: rows computed by another formula are not mixed with the new ones.)
            let agg_sig = hash_of((&vars, &catalog_sig, metrics.iter().map(|m| m.direction.as_str()).collect::<Vec<_>>(), score_sql("d", "a")));
            // `PINKWARD_NOW` (epoch µs) sets the moment by hand: two passes then compare, whatever time they run at.
            let now_us: i64 = match std::env::var("PINKWARD_NOW") {
                Ok(v) => v.trim().parse().context("PINKWARD_NOW: epoch microseconds")?,
                Err(_) => conn.query_row("SELECT epoch_us(get_current_timestamp())", [], |r| r.get(0))?,
            };
            conn.execute_batch(&format!("SET VARIABLE pw_now = {now_us}"))?;
            let since_us: Option<i64> = state.get("agg_now").and_then(|v| v.parse().ok());
            let scope = match since_us {
                Some(prev)
                    if !all_new
                        && full.is_empty()
                        && stage.is_some()
                        && state.get("agg") == Some(&agg_sig)
                        && has_column(conn, "metric_player", "score") =>
                {
                    Some(prev)
                }
                _ => None,
            };
            let champions = ChampionMetrics { metrics: champion_list.clone(), full: stage.is_none() || state.get("pcm") != Some(&pcm_sig) };
            let mut sorted = vec![mv_runs];
            sorted.extend(aggregate(conn, &state, &periods, longest, scope, &champions)?);
            if stage.is_some() {
                if all_new {
                    conn.execute_batch(
                        "CREATE OR REPLACE TABLE _metric_done AS SELECT DISTINCT match_key FROM stg_participants WHERE match_key IS NOT NULL",
                    )?;
                } else {
                    conn.execute_batch("INSERT INTO _metric_done SELECT match_key FROM _metric_new")?;
                }
                let mut kv: Vec<(String, String)> = (0..metrics.len())
                    .map(|i| (format!("metric:{}", metrics[i].name), sigs[i].clone()))
                    .collect();
                kv.extend(sorted.iter().map(Runs::state));
                kv.push(("player_games_gen".into(), games_gen));
                kv.push(("catalog".into(), catalog_sig));
                kv.push(("agg".into(), agg_sig));
                kv.push(("agg_now".into(), now_us.to_string()));
                kv.push(("stage".into(), stage_sig.clone()));
                kv.push(("pcm".into(), pcm_sig.clone()));
                state_write_all(conn, &kv)?;
                // The players that moved are read: they are for the next changes only.
                if exists(conn, "_state_moved_player_id") {
                    conn.execute_batch("DELETE FROM _state_moved_player_id")?;
                }
            }
            conn.execute_batch("DROP TABLE IF EXISTS _metric_new; DROP TABLE IF EXISTS _metric_moved;")?;
            Ok(runs)
        });
        let runs = res?;
        crate::transform::mark("metrics: done");
        if std::env::var_os("PINKWARD_TRACE").is_some() {
            for r in &runs {
                println!("    [trace] {}: {} {:.0} ms, {} rows", r.model, r.outcome, r.ms, r.rows.unwrap_or(0));
            }
        }
        out.runs.extend(runs);
        if metrics.is_empty() {
            return Ok(out);
        }
        out.runs.push(Run {
            model: "metrics".into(),
            outcome: "full",
            ms: started.elapsed().as_secs_f64() * 1000.0,
            rows: Some(count(conn, "metric_values")?),
        });
        Ok(out)
    })
}

/// The error of a query computing several metrics, with the name of the first one whose SQL does not bind (a typo, a
/// missing column): the error alone does not tell which file it comes from.
fn culprit(
    conn: &Connection,
    metrics: &[Metric],
    ids: &[usize],
    e: duckdb::Error,
) -> anyhow::Error {
    for &i in ids {
        let sql = wrap(
            &metrics[i],
            "player_id, match_key, role, CAST(value AS DOUBLE) AS value",
        );
        if let Err(own) = conn.prepare(&sql) {
            return anyhow::anyhow!(own).context(format!("metric {} failed", metrics[i].name));
        }
    }
    anyhow::anyhow!(e).context(format!(
        "one of {} metrics on the new games failed",
        ids.len()
    ))
}

/// Averages (`metric_player`), references, percentiles and periods, from `metric_values`, `metric_profile` and
/// `players`. `since`: the time (epoch µs) of the last aggregation, when only the players whose averages can have
/// moved since then are to be computed again; `None` computes every player.
/// Rows sorted, or aggregated, at once when a table keyed by player is written in full: beyond, it is done a range of
/// player ids at a time (`player_range`), in sort order.
const PLAYER_CHUNK_ROWS: i64 = 15_000_000;

/// The `k`th of `n` ranges of `player_id` (a hash: the players spread evenly), in sort order, as a condition starting
/// with ` AND` (empty when `n` is 1). NULL goes with the last range, as it sorts last.
fn player_range(k: i64, n: i64) -> String {
    let bound = |k: i64| (i64::MAX / n) * k;
    let mut range = vec![];
    if k > 0 {
        range.push(format!("player_id >= {}", bound(k)));
    }
    if k < n - 1 {
        range.push(format!("player_id < {}", bound(k + 1)));
    }
    if range.is_empty() {
        String::new()
    } else if k == n - 1 {
        format!(" AND ({} OR player_id IS NULL)", range.join(" AND "))
    } else {
        format!(" AND {}", range.join(" AND "))
    }
}

fn player_chunks(rows: i64) -> i64 {
    ((rows + PLAYER_CHUNK_ROWS - 1) / PLAYER_CHUNK_ROWS).max(1)
}

/// Tables read one player at a time (`metric_values`, `metric_player`, `player_champion_metric`,
/// `player_champion_games`) are written as sorted runs, numbered in `_run`: a pass appends its rows sorted by player as
/// a new run, then the two newest runs are merged (their rows written again, sorted, as one new run) while the older
/// is less than `RUN_RATIO` times as large as the newer. The runs grow geometrically: a player's lookup reads one row
/// group per run (about ten at 1,000,000 games), and a row is written again a few times in its life, so a pass costs in
/// proportion to its rows. Sorting the whole table again every 12 passes cost 90 s at 1,000,000 games, whatever the
/// lot.
const RUN_RATIO: i64 = 4;

/// The tables of an earlier version get `_run` (one run): called before the pass, in a transaction of its own (adding
/// the column to 600 million rows in the transaction of the pass ran out of memory before it ended).
pub fn migrate_runs(conn: &Connection) -> Result<()> {
    for table in [
        "metric_values",
        "metric_player",
        "player_champion_metric",
        "player_champion_games",
    ] {
        if exists(conn, table) && !has_column(conn, table, "_run") {
            conn.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN _run BIGINT DEFAULT 1"
            ))?;
        }
    }
    Ok(())
}

/// The runs of one table, oldest first: `(run, rows written)`, kept in `_state_metrics` (`runs:<table>`).
struct Runs {
    table: &'static str,
    order: &'static str,
    list: Vec<(i64, i64)>,
}

impl Runs {
    fn load(
        conn: &Connection,
        state: &BTreeMap<String, String>,
        table: &'static str,
        order: &'static str,
    ) -> Result<Self> {
        let mut runs = Runs {
            table,
            order,
            list: vec![],
        };
        if !exists(conn, table) {
            return Ok(runs);
        }
        if !has_column(conn, table, "_run") {
            migrate_runs(conn)?;
            runs.list = vec![(1, count(conn, table)?)];
            return Ok(runs);
        }
        let parsed: Option<Vec<(i64, i64)>> = state.get(&format!("runs:{table}")).map(|v| {
            v.split(',')
                .filter_map(|r| {
                    r.split_once(':')
                        .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
                })
                .collect()
        });
        runs.list = match parsed {
            Some(list) if !list.is_empty() => list,
            _ => {
                let mut stmt = conn.prepare(&format!(
                    "SELECT _run, count(*) FROM {table} GROUP BY _run ORDER BY _run"
                ))?;
                let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<Result<_, _>>()?
            }
        };
        Ok(runs)
    }

    fn next(&self) -> i64 {
        self.list.iter().map(|r| r.0).max().unwrap_or(0) + 1
    }

    /// The table was written in full, sorted, as run 1.
    fn reset(&mut self, conn: &Connection) -> Result<()> {
        self.list = vec![(1, count(conn, self.table)?)];
        Ok(())
    }

    /// Appends the rows of `select` (the table's columns but `_run`) as a new run, a range of players at a time when
    /// they are many, then merges the newest runs.
    fn append(&mut self, conn: &Connection, select: &str, rows_hint: i64) -> Result<()> {
        let (table, order, id) = (self.table, self.order, self.next());
        let n = player_chunks(rows_hint);
        let mut rows = 0;
        for k in 0..n {
            rows += conn.execute(
                &format!(
                    "INSERT INTO {table} BY NAME SELECT *, {id}::BIGINT AS _run FROM ({select}) WHERE true{} ORDER BY {order}",
                    player_range(k, n)
                ),
                [],
            )? as i64;
        }
        if rows > 0 {
            self.list.push((id, rows));
        }
        while let [.., (a, na), (b, nb)] = self.list[..] {
            if na >= RUN_RATIO * nb {
                break;
            }
            let id = self.next();
            let n = player_chunks(na + nb);
            let mut rows = 0;
            for k in 0..n {
                rows += conn.execute(
                    &format!(
                        "INSERT INTO {table} BY NAME SELECT * REPLACE ({id}::BIGINT AS _run) FROM {table}
                         WHERE _run IN ({a}, {b}){} ORDER BY {order}",
                        player_range(k, n)
                    ),
                    [],
                )? as i64;
            }
            conn.execute_batch(&format!("DELETE FROM {table} WHERE _run IN ({a}, {b})"))?;
            self.list.truncate(self.list.len() - 2);
            self.list.push((id, rows));
        }
        Ok(())
    }

    fn state(&self) -> (String, String) {
        (
            format!("runs:{}", self.table),
            self.list
                .iter()
                .map(|(a, b)| format!("{a}:{b}"))
                .collect::<Vec<_>>()
                .join(","),
        )
    }
}

const PCM_ORDER: &str = "player_id, role, period_days, champion, metric";
const PCG_ORDER: &str = "player_id, role, period_days, champion";

/// Where `aggregate` puts the range of players of a chunk in its query.
const WHO: &str = "/*range*/";

/// The metrics averaged per champion (`player_champion_metric`), and whether the table must be built again in full
/// (the list changed).
struct ChampionMetrics {
    metrics: Vec<String>,
    full: bool,
}

/// Returns the runs of the tables it writes sorted by player.
fn aggregate(
    conn: &Connection,
    state: &BTreeMap<String, String>,
    periods: &[u32],
    longest: u32,
    since_us: Option<i64>,
    champions: &ChampionMetrics,
) -> Result<Vec<Runs>> {
    let t = Instant::now();
    // The players whose averages are computed again: those of the new games, and those with a game that left one
    // of the shorter periods between the last aggregation and now.
    let who = match since_us {
        None => String::new(),
        Some(prev) => {
            let crossed: Vec<String> = periods
                .iter()
                .filter(|&&p| p < longest)
                .map(|&p| {
                    let then = format!("make_timestamp({prev}) - INTERVAL '{p} days'");
                    let now = format!("{NOW} - INTERVAL '{p} days'");
                    format!("game_start >= least({then}, {now}) AND game_start < greatest({then}, {now})")
                })
                .collect();
            let crossed = if crossed.is_empty() {
                "false".to_string()
            } else {
                crossed.join(" OR ")
            };
            // ... and those a model keyed by player computed again (their player-grain metrics, their row in
            // `players`).
            let moved = if exists(conn, "_state_moved_player_id") {
                " UNION SELECT player_id FROM _state_moved_player_id"
            } else {
                ""
            };
            conn.execute_batch(&format!(
                "CREATE OR REPLACE TEMP TABLE _agg_players AS
                 SELECT player_id FROM player_games WHERE match_key IN (SELECT match_key FROM _metric_new)
                 UNION SELECT player_id FROM player_games WHERE {crossed}{moved}"
            ))?;
            " AND player_id IN (SELECT player_id FROM _agg_players)".to_string()
        }
    };
    // One row per metric, player, role and period (when the player played in it), from one scan of `metric_values`
    // for every period. Player-grain metrics (no date per game) only exist for the longest period.
    let filtered: Vec<String> = periods
        .iter()
        .map(|&p| {
            let w = since("s.game_start", p, longest);
            format!(
                "count(*) FILTER (WHERE {w}) AS n{p}, avg(v.value) FILTER (WHERE {w}) AS a{p},
                 coalesce(stddev_pop(v.value) FILTER (WHERE {w}), 0) AS s{p}"
            )
        })
        .collect();
    let per_period: Vec<String> = periods
        .iter()
        .map(|&p| {
            format!(
                "SELECT metric, player_id, role, {p}::INTEGER AS period_days, n{p} AS games, a{p} AS avg_value, s{p} AS stddev
                 FROM a WHERE n{p} > 0"
            )
        })
        .collect();
    let select = format!(
        "WITH a AS MATERIALIZED (
             SELECT v.metric, v.player_id, v.role, {}
             FROM metric_values v JOIN _match_start s USING (match_key)
             WHERE true{who}{WHO} GROUP BY v.metric, v.player_id, v.role
         ),
         raw AS (
             {}
             UNION ALL
             SELECT metric, player_id, role, {longest}::INTEGER, games, value, NULL FROM metric_profile WHERE true{who}{WHO}
         )
         SELECT r.metric, r.player_id, r.role, r.period_days, r.games, r.avg_value, r.stddev,
             {} AS score
         FROM raw r JOIN metric_catalog c USING (metric)
         ORDER BY r.player_id, r.period_days, r.metric",
        filtered.join(",\n"),
        per_period.join("\nUNION ALL\n"),
        score_sql("c.direction", "r.avg_value")
    );
    // The start of the games of the players computed again (of every game when they all are): a player's metric
    // values are of their own games.
    let own = if since_us.is_some() {
        " WHERE player_id IN (SELECT player_id FROM _agg_players)"
    } else {
        ""
    };
    conn.execute_batch(&format!(
        "CREATE OR REPLACE TEMP TABLE _match_start AS SELECT match_key, any_value(game_start) AS game_start FROM player_games{own} GROUP BY match_key;",
    ))?;
    if since_us.is_none() {
        // Every player, a range of player ids at a time: one grouping of the whole `metric_values` held every group
        // in memory and ran out of it (at 100,000 games with 4 GB). The ranges follow the sort order, so the table
        // is written sorted, and the zone maps of `metric_values` (sorted by player) skip the other rows.
        let n = player_chunks(count(conn, "metric_values")?);
        for k in 0..n {
            let range = player_range(k, n);
            let sql = select.replace(WHO, &range);
            let stmt = if k == 0 {
                format!("CREATE OR REPLACE TABLE metric_player AS SELECT *, 1::BIGINT AS _run FROM ({sql}) ORDER BY player_id, period_days, metric")
            } else {
                format!("INSERT INTO metric_player SELECT *, 1::BIGINT AS _run FROM ({sql}) ORDER BY player_id, period_days, metric")
            };
            conn.execute_batch(&stmt)
                .context("aggregating metrics by period")?;
        }
    }
    let mut mp_runs = Runs::load(
        conn,
        state,
        "metric_player",
        "player_id, period_days, metric",
    )?;
    if since_us.is_none() {
        mp_runs.reset(conn)?;
    } else {
        conn.execute_batch(
            "DELETE FROM metric_player WHERE player_id IN (SELECT player_id FROM _agg_players)",
        )?;
        let sql = select.replace(WHO, "");
        mp_runs
            .append(conn, &sql, 0)
            .context("aggregating metrics by period")?;
    }
    let moved = if since_us.is_some() {
        count(conn, "_agg_players")?.to_string()
    } else {
        "every".into()
    };
    println!(
        "  metric_player: {} rows, {moved} players computed ({:.1?})",
        count(conn, "metric_player")?,
        t.elapsed()
    );

    // The reference is the sorted distribution of the scores of the players with enough games,
    // stored as distinct scores with the number of references below and equal. A `-infinity`
    // row per group lets an ASOF join find the group's size even for a score below everyone.
    // Every percentile of the pass is the rank of a reference row (a player is ranked only with enough games, so
    // they are part of the reference): the rows are ranked once, by window functions over integer group numbers
    // (`_ref_groups`, numbered in the order the reference is written), and the reference and the percentiles both
    // come from that ranking. A window over the distinct scores and an ASOF join of every percentile, on the
    // names of the groups, cost three times as much at 1,000,000 games (29 s against 10). `grp` is the group's number,
    // for the ASOF joins of the ratings (on an integer, three times faster than on the three names).
    let t = Instant::now();
    conn.execute_batch(
        "CREATE OR REPLACE TEMP TABLE _ref_rows AS
         SELECT metric, role, period_days, player_id, score FROM metric_player
         WHERE games >= coalesce(getvariable('percentile_min_games'), 10) AND role IS NOT NULL AND isfinite(score);
         CREATE OR REPLACE TEMP TABLE _ref_groups AS
         SELECT metric, role, period_days, row_number() OVER (ORDER BY role, period_days, metric) AS g
         FROM (SELECT DISTINCT metric, role, period_days FROM _ref_rows);
         CREATE OR REPLACE TEMP TABLE _ranked AS
         SELECT g, player_id, score, below, CAST(round(le * total) AS BIGINT) - below AS equal, total FROM (
             SELECT x.g, r.player_id, r.score, rank() OVER w - 1 AS below, cume_dist() OVER w AS le,
                 count(*) OVER (PARTITION BY x.g) AS total
             FROM _ref_rows r JOIN _ref_groups x USING (metric, role, period_days)
             WINDOW w AS (PARTITION BY x.g ORDER BY r.score)
         );
         DROP TABLE _ref_rows;
         CREATE OR REPLACE TABLE metric_reference AS
         SELECT x.metric, x.role, x.period_days, r.score, r.below, r.equal, r.total, r.g AS grp FROM (
             SELECT g, score, any_value(below) AS below, any_value(equal) AS equal, any_value(total) AS total
             FROM _ranked GROUP BY g, score
             UNION ALL
             SELECT g, '-infinity'::DOUBLE, 0::BIGINT, 0::BIGINT, any_value(total) FROM _ranked GROUP BY g
         ) r JOIN _ref_groups x USING (g)
         ORDER BY r.g, r.score;",
    )?;
    println!(
        "  metric_reference: {} rows ({:.1?})",
        count(conn, "metric_reference")?,
        t.elapsed()
    );

    // Games of every player of `players` per role and champion, for every period (`player_champion_games`), and the
    // averages per champion of the featured match metrics and of the metrics the ratings weigh
    // (`player_champion_metric`): the player sheet's champion pool and the champion ratings rank them in the
    // reference without reading `metric_values`. Like the averages, only the players computed again, unless every
    // one is (or the list of metrics changed).
    let t = Instant::now();
    let min_games = "CAST(coalesce(getvariable('rating_min_games'), 3) AS BIGINT)";
    let pc_counts = periods
        .iter()
        .map(|&p| {
            format!(
                "count(*) FILTER (WHERE {}) AS n{p}",
                since("g.game_start", p, longest)
            )
        })
        .collect::<Vec<_>>()
        .join(",\n        ");
    let avgs = periods
        .iter()
        .map(|&p| {
            format!(
                "avg(v.value) FILTER (WHERE {}) AS a{p}",
                since("g.game_start", p, longest)
            )
        })
        .collect::<Vec<_>>()
        .join(",\n        ");
    let raws = periods
        .iter()
        .map(|&p| {
            format!(
                "SELECT av.metric, av.player_id, av.role, av.champion, {p}::INTEGER AS period_days, c.n{p} AS games, av.a{p} AS avg_value
        FROM av JOIN _pcg c ON c.player_id = av.player_id AND c.role = av.role AND c.champion = av.champion
        WHERE av.a{p} IS NOT NULL AND c.n{p} >= {min_games}"
            )
        })
        .collect::<Vec<_>>()
        .join("\n        UNION ALL\n        ");
    let pcg_rows = periods
        .iter()
        .map(|&p| {
            format!(
                "SELECT player_id, role, champion, {p}::INTEGER AS period_days, n{p} AS games FROM _pcg WHERE n{p} > 0"
            )
        })
        .collect::<Vec<_>>()
        .join("\nUNION ALL\n");
    let incremental = since_us.is_some()
        && !champions.full
        && exists(conn, "player_champion_metric")
        && exists(conn, "player_champion_games");
    let (who, vwho) = if incremental {
        (
            " AND g.player_id IN (SELECT player_id FROM _agg_players)",
            " AND v.player_id IN (SELECT player_id FROM _agg_players)",
        )
    } else {
        ("", "")
    };
    let listed = if champions.metrics.is_empty() {
        "false".to_string()
    } else {
        format!(
            "v.metric IN ({})",
            champions
                .metrics
                .iter()
                .map(|m| format!("'{}'", lit(m)))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    conn.execute_batch(&format!(
        "CREATE OR REPLACE TEMP TABLE _pcg AS
         SELECT g.player_id, g.role, g.champion_name AS champion,
             {pc_counts}
         FROM player_games g
         WHERE g.player_id IN (SELECT player_id FROM players) AND g.role IS NOT NULL AND g.champion_name IS NOT NULL{who}
         GROUP BY ALL"
    ))?;
    let body = format!(
        "WITH av AS (
             SELECT v.metric, v.player_id, v.role, g.champion_name AS champion,
                 {avgs}
             FROM metric_values v
             JOIN (
                 SELECT g.player_id, g.match_key, g.champion_name, g.game_start FROM player_games g
                 SEMI JOIN _pcg c ON c.player_id = g.player_id AND c.role = g.role AND c.champion = g.champion_name
                     AND c.n{longest} >= {min_games}
             ) g ON g.player_id = v.player_id AND g.match_key = v.match_key
             WHERE {listed}{vwho}
             GROUP BY 1,2,3,4
         ),
         raw AS (
             {raws}
         )
         SELECT metric, player_id, role, champion, period_days, games, avg_value FROM raw"
    );
    let (pcm_order, pcg_order) = (PCM_ORDER, PCG_ORDER);
    let mut pcm_runs;
    let mut pcg_runs;
    if incremental {
        // A sorted run per pass, like `metric_player`.
        pcm_runs = Runs::load(conn, state, "player_champion_metric", PCM_ORDER)?;
        pcg_runs = Runs::load(conn, state, "player_champion_games", PCG_ORDER)?;
        conn.execute_batch(
            "DELETE FROM player_champion_metric WHERE player_id IN (SELECT player_id FROM _agg_players);
             DELETE FROM player_champion_games WHERE player_id IN (SELECT player_id FROM _agg_players);",
        )?;
        pcm_runs.append(conn, &body, 0)?;
        pcg_runs.append(conn, &pcg_rows, 0)?;
    } else {
        conn.execute_batch(&format!(
            "CREATE OR REPLACE TABLE player_champion_metric AS SELECT *, 1::BIGINT AS _run FROM ({body}) ORDER BY {pcm_order};
             CREATE OR REPLACE TABLE player_champion_games AS SELECT *, 1::BIGINT AS _run FROM ({pcg_rows}) ORDER BY {pcg_order};"
        ))?;
        pcm_runs = Runs::load(conn, state, "player_champion_metric", PCM_ORDER)?;
        pcg_runs = Runs::load(conn, state, "player_champion_games", PCG_ORDER)?;
        pcm_runs.reset(conn)?;
        pcg_runs.reset(conn)?;
    }
    conn.execute_batch("DROP TABLE _pcg")?;
    println!(
        "  player_champion_metric: {} rows ({:.1?})",
        count(conn, "player_champion_metric")?,
        t.elapsed()
    );

    // The percentiles of a player and role in one row per period, as tenths of a point in the
    // order of the catalog sorted by metric (player-grain metrics, which only exist for the
    // longest period, repeated in the others): a narrow column, so that a page is one cheap lookup.
    // They move for everybody whenever the reference does: they live here only, not in `metric_player`.
    let t = Instant::now();
    // `PERCENTILE_SQL` on a score that is in the reference.
    conn.execute_batch(
        "CREATE OR REPLACE TEMP TABLE _pct AS
         SELECT r.player_id, x.role, x.period_days, x.metric, round(100 * (r.below + 0.5 * r.equal) / r.total, 1) AS percentile
         FROM _ranked r JOIN _ref_groups x USING (g)
         WHERE r.player_id IN (SELECT player_id FROM players);
         DROP TABLE _ranked; DROP TABLE _ref_groups;",
    )?;
    crate::transform::mark("metrics: percentiles ranked");
    let mut sources =
        vec!["SELECT player_id, role, period_days, metric, percentile FROM _pct".to_string()];
    for &p in periods.iter().filter(|&&p| p != longest) {
        sources.push(format!(
            "SELECT x.player_id, x.role, {p}::INTEGER, x.metric, x.percentile FROM _pct x JOIN metric_catalog c USING (metric)
             WHERE c.grain = 'player' AND x.period_days = {longest}"
        ));
    }
    // Every (player, role, period) gets a slot per metric of the catalog, NULL where it has no percentile: the list
    // is aggregated in the catalog's order over that grid (a map of the percentiles read 79 times per row cost 9 s
    // at 1,000,000 games, the grid 2.5 s).
    conn.execute_batch("SET preserve_insertion_order = true")?;
    conn.execute_batch(&format!(
        "CREATE OR REPLACE TEMP TABLE _pct_pos AS
         SELECT t.player_id, t.role, t.period_days, c.pos, CAST(round(10 * t.percentile) AS SMALLINT) AS tenths
         FROM ({}) t(player_id, role, period_days, metric, percentile)
         JOIN (SELECT metric, row_number() OVER (ORDER BY metric) AS pos FROM metric_catalog) c USING (metric);
         CREATE OR REPLACE TABLE player_percentiles AS
         WITH g AS (SELECT DISTINCT player_id, role, period_days FROM _pct_pos)
         SELECT g.player_id, g.role, g.period_days, list(s.tenths ORDER BY c.pos) AS tenths
         FROM g
         CROSS JOIN (SELECT row_number() OVER (ORDER BY metric) AS pos FROM metric_catalog) c
         LEFT JOIN _pct_pos s ON s.player_id = g.player_id AND s.role = g.role AND s.period_days = g.period_days AND s.pos = c.pos
         GROUP BY g.player_id, g.role, g.period_days
         ORDER BY g.player_id, g.period_days;
         DROP TABLE _pct; DROP TABLE _pct_pos;",
        sources.join(" UNION ALL ")
    ))?;
    conn.execute_batch("SET preserve_insertion_order = false")?;
    println!(
        "  player_percentiles: {} rows ({:.1?})",
        count(conn, "player_percentiles")?,
        t.elapsed()
    );

    // Like the averages: only the players computed again, unless every one is.
    let t = Instant::now();
    let own_g = if since_us.is_some() {
        " AND g.player_id IN (SELECT player_id FROM _agg_players)"
    } else {
        ""
    };
    let per_period: Vec<String> = periods
        .iter()
        .map(|&p| {
            format!(
                "SELECT g.player_id, {p}::INTEGER AS period_days, count(*) AS games, avg(g.win::INTEGER) AS winrate, mode(g.role ORDER BY g.game_start DESC) AS main_role
                 FROM player_games g WHERE g.player_id IN (SELECT player_id FROM players) AND {}{own_g}
                 GROUP BY g.player_id",
                since("g.game_start", p, longest)
            )
        })
        .collect();
    let per_period = per_period.join("\nUNION ALL\n");
    if since_us.is_none() {
        conn.execute_batch(&format!(
            "CREATE OR REPLACE TABLE player_period AS {per_period} ORDER BY player_id, period_days;
             CREATE OR REPLACE TABLE metric_periods AS SELECT * FROM (VALUES {}) t(period_days);",
            periods
                .iter()
                .map(|p| format!("({p})"))
                .collect::<Vec<_>>()
                .join(", ")
        ))?;
    } else {
        conn.execute_batch(&format!(
            "DELETE FROM player_period WHERE player_id IN (SELECT player_id FROM _agg_players);
             INSERT INTO player_period {per_period} ORDER BY player_id, period_days;"
        ))?;
    }
    conn.execute_batch("DROP TABLE _match_start; DROP TABLE IF EXISTS _agg_players;")?;
    println!(
        "  player_period: {} rows ({:.1?})",
        count(conn, "player_period")?,
        t.elapsed()
    );
    Ok(vec![mp_runs, pcm_runs, pcg_runs])
}

/// `player_list`: what the API's list of players reads, one row per player and period, with the player's columns,
/// the percentiles of their main role and its scores of every rating (`scores`: one per rating, in the order of their
/// names, SQL over `player_rating` grouped by player, role and period; `NULL::DOUBLE[]` without ratings): a page is a
/// scan of one table. Joining `player_period` to `players`, the percentiles and the ratings at every request cost 180
/// to 260 ms at 1,000,000 games. Written by the ratings stage at every pass (the percentiles move anyway).
pub fn player_list(conn: &Connection, scores: &str) -> Result<()> {
    let t = Instant::now();
    conn.execute_batch(&format!(
        "CREATE OR REPLACE TABLE player_list AS
         SELECT pp.period_days, pp.player_id, p.puuid, p.riot_id, pp.main_role, p.tier, p.rank, p.league_points,
             pp.games, pp.winrate, coalesce(p.tracked, false) AS tracked, pc.tenths, r.scores AS ratings
         FROM player_period pp JOIN players p ON p.player_id = pp.player_id
         LEFT JOIN player_percentiles pc
             ON pc.player_id = pp.player_id AND pc.period_days = pp.period_days AND pc.role = pp.main_role
         LEFT JOIN ({scores}) r(player_id, role, period_days, scores)
             ON r.player_id = pp.player_id AND r.period_days = pp.period_days AND r.role = pp.main_role
         ORDER BY pp.period_days, p.league_points DESC NULLS LAST"
    ))?;
    println!(
        "  player_list: {} rows ({:.1?})",
        count(conn, "player_list")?,
        t.elapsed()
    );
    Ok(())
}

/// Appends the work of a pass to `_run_stats(run_at, model, outcome, ms, rows)` and warns, in the output, about a
/// step that took more than twice the median of its last 10 comparable passes (same kind: from scratch or incremental).
/// Steps that did nothing are not recorded, except the stages (`metrics`, `ratings`), once per pass.
pub fn record_runs(db: &Db, runs: &[Run]) -> Result<Vec<String>> {
    db.with(|conn| {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS _run_stats(run_at TIMESTAMP, model VARCHAR, outcome VARCHAR, ms DOUBLE, rows BIGINT)",
        )?;
        // A noise floor: a step of a few milliseconds is not worth a warning.
        const FLOOR_MS: f64 = 200.0;
        let kind = |outcome: &str| match outcome {
            "appended" => "appended",
            "skipped" => "skipped",
            _ => "full",
        };
        // The last 10 comparable steps of every model, read at once: one query and one transaction per pass.
        let mut past: BTreeMap<(String, String), Vec<f64>> = BTreeMap::new();
        {
            let mut stmt = conn.prepare(
                "SELECT model, k, ms FROM (
                     SELECT model, CASE WHEN outcome IN ('appended', 'skipped') THEN outcome ELSE 'full' END AS k, ms,
                         row_number() OVER (PARTITION BY model, k ORDER BY run_at DESC) AS n
                     FROM _run_stats
                 ) WHERE n <= 10",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, f64>(2)?))
            })?;
            for row in rows {
                let (model, k, ms) = row?;
                past.entry((model, k)).or_default().push(ms);
            }
        }
        let mut warnings = vec![];
        for r in runs {
            let Some(past) = past.get(&(r.model.clone(), kind(r.outcome).to_string())) else {
                continue;
            };
            if past.len() >= 3 && r.ms > FLOOR_MS {
                let mut sorted = past.clone();
                sorted.sort_by(|a, b| a.total_cmp(b));
                let median = (sorted[(sorted.len() - 1) / 2] + sorted[sorted.len() / 2]) / 2.0;
                if r.ms > 2.0 * median {
                    let line = format!(
                        "  warning: {} took {:.1} s ({}), {:.1}x the median of its last {} comparable passes ({:.1} s)",
                        r.model,
                        r.ms / 1000.0,
                        r.outcome,
                        r.ms / median.max(1.0),
                        past.len(),
                        median / 1000.0
                    );
                    println!("{line}");
                    warnings.push(line);
                }
            }
        }
        crate::db::transaction(conn, || -> Result<()> {
            let mut stmt = conn.prepare(
                "INSERT INTO _run_stats VALUES (get_current_timestamp()::TIMESTAMP, ?, ?, ?, ?)",
            )?;
            for r in runs {
                stmt.execute(params![r.model, r.outcome, r.ms, r.rows])?;
            }
            conn.execute_batch(
                "DELETE FROM _run_stats WHERE run_at < get_current_timestamp()::TIMESTAMP - INTERVAL 90 DAYS",
            )?;
            Ok(())
        })?;
        Ok(warnings)
    })
}

/// A small lab shared by the engine and API tests: three jungle players with games 1 to 21 days old.
#[cfg(test)]
pub mod fixture {
    use super::*;

    pub fn memory_db() -> Db {
        let conn = Connection::open_in_memory().unwrap();
        crate::keys::install(&conn).unwrap();
        Db(std::sync::Arc::new(std::sync::Mutex::new(conn)))
    }

    /// Match, days ago, puuid, champion, value.
    const GAMES: [(&str, i32, &str, &str, f64); 8] = [
        ("EUW1_1", 1, "a", "Nidalee", 10.0),
        ("EUW1_1", 1, "b", "Nidalee", 1.0),
        ("EUW1_2", 2, "a", "Nidalee", 20.0),
        ("EUW1_2", 2, "b", "Nidalee", 3.0),
        ("EUW1_3", 3, "a", "Lee Sin", 40.0),
        ("EUW1_4", 20, "b", "Lee Sin", 100.0),
        ("EUW1_4", 20, "c", "Nidalee", 5.0),
        ("EUW1_5", 21, "c", "Nidalee", 7.0),
    ];

    /// `a`: 3 games in 3 days (2 on Nidalee, 1 on Lee Sin). `b`: 2 games in 3 days and an old one.
    /// `c`: 2 games, both older than 14 days. Metric `m` (higher) and `l` (lower) hold the values below.
    pub fn db() -> Db {
        let db = memory_db();
        let rows: Vec<String> = GAMES
            .iter()
            .map(|(m, d, p, c, _)| {
                format!("('{m}', '{p}', 100, make_timestamp(epoch_us(get_current_timestamp())) - INTERVAL '{d} days', {}, '{c}', 'JUNGLE', true, 2, 1, 3, '{}#1')", if *c == "Nidalee" { 1 } else { 2 }, p.to_uppercase())
            })
            .collect();
        db.with(|c| {
            c.execute_batch(&format!(
                "CREATE TABLE stg_participants AS SELECT pw_match_key(match_id) AS match_key, pw_player_id(puuid) AS player_id, * FROM (VALUES {}) t(match_id, puuid, team_id, game_start, champion_id, champion_name, role, win, kills, deaths, assists, riot_id);
                 CREATE TABLE players AS SELECT pw_player_id(puuid) AS player_id, * FROM (VALUES
                     ('a', 'A#1', 'JUNGLE', 3, 1.0, 'MASTER', 'I', 500, true),
                     ('b', 'B#1', 'JUNGLE', 3, 1.0, 'CHALLENGER', 'I', 800, false),
                     ('c', 'C#1', 'JUNGLE', 2, 1.0, 'MASTER', 'I', 100, false)
                 ) t(puuid, riot_id, main_role, games, winrate, tier, rank, league_points, tracked);
                 SET VARIABLE percentile_min_games = 1;
                 SET VARIABLE periods_days = '7,30';",
                rows.join(", ")
            ))?;
            Ok(())
        })
        .unwrap();
        build(&db, &metrics()).unwrap();
        db
    }

    /// The metrics of the fixture: `m` and `l` per game, `p` per player.
    pub fn metrics() -> Vec<Metric> {
        let values: Vec<String> = GAMES
            .iter()
            .map(|(m, _, p, _, v)| format!("('{p}', '{m}', 'JUNGLE', {v})"))
            .collect();
        let per_match = |name: &str, header: &str| {
            parse_metric(
                name,
                &format!(
                    "{header}\nSELECT pw_player_id(puuid) AS player_id, pw_match_key(match_id) AS match_key, role, value FROM (VALUES {}) t(puuid, match_id, role, value)",
                    values.join(", ")
                ),
            )
            .unwrap()
        };
        vec![
            per_match("m", "-- category: combat\n-- featured: true"),
            per_match("l", "-- direction: lower"),
            parse_metric(
                "p",
                "-- grain: player\n-- direction: none\nSELECT pw_player_id(puuid) AS player_id, role, value, games FROM (VALUES ('a','JUNGLE',0.2,5),('b','JUNGLE',0.6,3)) t(puuid, role, value, games)",
            )
            .unwrap(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::*;
    use super::*;

    #[test]
    fn reads_header() {
        let m = parse_metric(
            "gold",
            "-- label: Écart d'or\n-- short: ÉO@15\n-- description: Or: moins l'autre\n-- direction: lower\n-- unit: or\n-- featured: true\nSELECT 1",
        )
        .unwrap();
        assert_eq!(m.label, "Écart d'or");
        assert_eq!(m.short, "ÉO@15");
        // without `short`, the label
        assert_eq!(
            parse_metric("x", "-- label: Gold\nSELECT 1").unwrap().short,
            "Gold"
        );
        assert_eq!(parse_metric("x", "SELECT 1").unwrap().short, "x");
        assert_eq!(m.description, "Or: moins l'autre");
        assert_eq!(m.direction, Direction::Lower);
        assert!(m.featured);
        assert_eq!(m.unit, "or");
    }

    #[test]
    fn header_direction() {
        let dir = |h: &str| parse_metric("x", &format!("{h}\nSELECT 1")).map(|m| m.direction);
        assert_eq!(dir("-- direction: none").unwrap(), Direction::None);
        assert_eq!(dir("-- direction: Higher").unwrap(), Direction::Higher);
        // the former header is still read, `direction` wins when both are there
        assert_eq!(dir("-- higher_is_better: false").unwrap(), Direction::Lower);
        assert_eq!(dir("-- higher_is_better: true").unwrap(), Direction::Higher);
        assert_eq!(
            dir("-- higher_is_better: false\n-- direction: none").unwrap(),
            Direction::None
        );
        assert!(dir("-- direction: up").is_err());
        assert!(dir("-- higher_is_better: maybe").is_err());
        assert!(dir("-- featured: yes").is_err());
    }

    #[test]
    fn every_metric_file_declares_its_direction() {
        let metrics = load(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("metrics")
                .as_path(),
        )
        .unwrap();
        assert!(metrics.len() > 70);
        let none: Vec<_> = metrics
            .iter()
            .filter(|m| m.direction == Direction::None)
            .map(|m| m.name.as_str())
            .collect();
        assert!(none.contains(&"prof_pool_size") && none.contains(&"lane_first_back"));
        assert!(metrics.iter().filter(|m| m.featured).count() >= 8);
        for m in &metrics {
            assert!(
                !(m.featured && m.direction == Direction::None),
                "{} is featured but has no direction",
                m.name
            );
            assert!(!m.sql.contains("higher_is_better"), "{}", m.name);
            // every shipped metric is in French, with texts of its own
            let fr = m
                .i18n
                .get("fr")
                .unwrap_or_else(|| panic!("{} has no French texts", m.name));
            assert!(
                [&fr.label, &fr.short, &fr.description]
                    .iter()
                    .all(|t| !t.is_empty()),
                "{}",
                m.name
            );
            assert_ne!(
                fr.description, m.description,
                "{} is not translated",
                m.name
            );
        }
    }

    #[test]
    fn translations_fall_back_to_the_default_text() {
        let m = parse_metric(
            "x",
            "-- label: Gold\n-- short: GD\n-- description: Gold diff\n-- label.fr: Or\n-- short.pt-br: OU\nSELECT 1",
        )
        .unwrap();
        let fr = &m.i18n["fr"];
        assert_eq!(
            (
                fr.label.as_str(),
                fr.short.as_str(),
                fr.description.as_str()
            ),
            ("Or", "GD", "Gold diff")
        );
        assert_eq!(m.i18n["pt-br"].short, "OU");
        // no short of its own: the translated label stands in
        let m = parse_metric("y", "-- label: Gold\n-- label.fr: Or\nSELECT 1").unwrap();
        assert_eq!(m.i18n["fr"].short, "Or");
        assert!(parse_metric("z", "-- label: Gold\nSELECT 1")
            .unwrap()
            .i18n
            .is_empty());
        // the texts alone do not change what a metric computes
        assert_eq!(
            computed_sql("-- label: A\n-- label.fr: B\n-- unit: x\nSELECT 1"),
            computed_sql("-- label: C\n-- unit: x\nSELECT 1")
        );
    }

    #[test]
    fn header_defaults_and_errors() {
        let m = parse_metric("x", "SELECT 1").unwrap();
        assert_eq!(
            (m.label.as_str(), m.direction, m.unit.as_str(), m.featured),
            ("x", Direction::Higher, "", false)
        );
    }

    #[test]
    fn header_category_and_grain() {
        let m = parse_metric("x", "-- category: Profile\n-- grain: player\nSELECT 1").unwrap();
        assert_eq!((m.category.as_str(), m.grain), ("profile", Grain::Player));
        let d = parse_metric("x", "SELECT 1").unwrap();
        assert_eq!((d.category.as_str(), d.grain), ("other", Grain::Match));
        assert!(parse_metric("x", "-- category: fun\nSELECT 1").is_err());
        assert!(parse_metric("x", "-- grain: team\nSELECT 1").is_err());
    }

    fn get(db: &Db, sql: &str) -> f64 {
        db.with(|c| Ok(c.query_row(sql, [], |r| r.get::<_, f64>(0))?))
            .unwrap()
    }

    fn pct(db: &Db, metric: &str, puuid: &str, period: u32) -> f64 {
        get(db, &format!("SELECT tenths[list_position((SELECT list(metric ORDER BY metric) FROM metric_catalog), '{metric}')] / 10 FROM player_percentiles WHERE player_id = pw_player_id('{puuid}') AND period_days = {period}"))
    }

    #[test]
    fn percentiles_by_period() {
        let db = db();
        // 7 days: a (avg 23.3 over 3 games) and b (avg 2 over 2) only
        assert_eq!(get(&db, "SELECT avg_value FROM metric_player WHERE metric = 'm' AND player_id = pw_player_id('a') AND period_days = 7").round(), 23.0);
        assert_eq!(get(&db, "SELECT games::DOUBLE FROM metric_player WHERE metric = 'm' AND player_id = pw_player_id('b') AND period_days = 7"), 2.0);
        assert_eq!(pct(&db, "m", "a", 7), 75.0);
        assert_eq!(pct(&db, "m", "b", 7), 25.0);
        // c only played 15+ days ago: no row in 7 days, one in 30
        assert_eq!(
            get(
                &db,
                "SELECT count(*)::DOUBLE FROM metric_player WHERE player_id = pw_player_id('c') AND period_days = 7"
            ),
            0.0
        );
        assert_eq!(
            get(
                &db,
                "SELECT count(*)::DOUBLE FROM player_period WHERE player_id = pw_player_id('c') AND period_days = 7"
            ),
            0.0
        );
        assert_eq!(
            get(
                &db,
                "SELECT games::DOUBLE FROM player_period WHERE player_id = pw_player_id('c') AND period_days = 30"
            ),
            2.0
        );
        // the longest period is the whole history: b's old 100 counts there only
        assert_eq!(pct(&db, "m", "b", 30), 83.3);
        assert_eq!(pct(&db, "m", "a", 30), 50.0);
        assert_eq!(pct(&db, "m", "c", 30), 16.7);
        assert_eq!(get(&db, "SELECT total::DOUBLE FROM metric_reference WHERE metric = 'm' AND role = 'JUNGLE' AND period_days = 7 AND score = '-infinity'::DOUBLE"), 2.0);
        // the reference is stored for every period
        assert_eq!(get(&db, "SELECT total::DOUBLE FROM metric_reference WHERE metric = 'm' AND role = 'JUNGLE' AND period_days = 30 AND score = '-infinity'::DOUBLE"), 3.0);
        assert_eq!(get(&db, "SELECT count(*)::DOUBLE FROM metric_periods"), 2.0);
    }

    /// Between two passes with nothing new, only the players with a game that left a period since the last one
    /// are computed again, and they get what a pass from scratch gives.
    #[test]
    fn players_with_a_game_leaving_a_period_are_computed_again() {
        let db = db();
        let ms = metrics();
        let deps = vec![
            Deps {
                raw: true,
                ..Deps::default()
            };
            ms.len()
        ];
        let db_name: String = db
            .with(|c| Ok(c.query_row("SELECT current_database()", [], |r| r.get(0))?))
            .unwrap();
        let stage = Stage {
            deps: &deps,
            params: String::new(),
            db_name,
            arrival: false,
        };
        build_stage(&db, &ms, Some(&stage), &BTreeSet::new()).unwrap();
        let rows = |db: &Db, who: &str| -> String {
            db.with(|c| {
                Ok(c.query_row(
                    &format!(
                        "SELECT string_agg(concat_ws(' ', metric, role, period_days, games, avg_value, stddev), ', ' ORDER BY metric, period_days)
                         FROM metric_player WHERE player_id = pw_player_id('{who}')"
                    ),
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
        };
        let fresh: Vec<String> = ["a", "b", "c"].iter().map(|p| rows(&db, p)).collect();
        // The last aggregation was 15 days ago (games 7 to 22 days old have left the 7-day period since), and every
        // average went stale.
        db.with(|c| {
            Ok(c.execute_batch(
                "UPDATE _state_metrics SET value = (epoch_us(get_current_timestamp()) - 15 * 86400000000)::VARCHAR WHERE key = 'agg_now';
                 UPDATE _state_metrics SET value = 'another day' WHERE key = 'stage';
                 UPDATE metric_player SET avg_value = -1;",
            )?)
        })
        .unwrap();
        build_stage(&db, &ms, Some(&stage), &BTreeSet::new()).unwrap();
        // b and c played 20 and 21 days ago: computed again; a did not, and keeps what it had
        assert_eq!(rows(&db, "b"), fresh[1]);
        assert_eq!(rows(&db, "c"), fresh[2]);
        assert_eq!(
            get(
                &db,
                "SELECT max(avg_value) FROM metric_player WHERE player_id = pw_player_id('a')"
            ),
            -1.0
        );
    }

    #[test]
    fn direction_orders_the_percentile() {
        let db = db();
        // `l` is lower-is-better on the same values: the ranking flips
        assert_eq!(pct(&db, "l", "b", 30), 16.7);
        assert_eq!(pct(&db, "l", "c", 30), 83.3);
        // player grain: only the longest period, `none` ranks by position (higher value, higher percentile)
        assert_eq!(
            get(
                &db,
                "SELECT count(*)::DOUBLE FROM metric_player WHERE metric = 'p' AND period_days = 7"
            ),
            0.0
        );
        assert_eq!(pct(&db, "p", "b", 30), 75.0);
        assert_eq!(pct(&db, "p", "a", 30), 25.0);
        assert_eq!(get(&db, "SELECT count(*)::DOUBLE FROM metric_catalog WHERE metric = 'p' AND direction = 'none' AND grain = 'player'"), 1.0);
        assert_eq!(
            get(
                &db,
                "SELECT count(*)::DOUBLE FROM metric_catalog WHERE featured"
            ),
            1.0
        );
    }

    #[test]
    fn stddev_and_reference_minimum() {
        let db = db();
        db.with(|c| Ok(c.execute_batch("SET VARIABLE percentile_min_games = 3")?))
            .unwrap();
        build(&db, &[parse_metric("m", "SELECT pw_player_id(puuid) AS player_id, pw_match_key(match_id) AS match_key, role, value FROM (VALUES ('a','EUW1_1','JUNGLE',2.0),('a','EUW1_2','JUNGLE',4.0),('b','EUW1_1','JUNGLE',10.0),('b','EUW1_2','JUNGLE',10.0),('c','EUW1_4','JUNGLE',1.0)) t(puuid, match_id, role, value)").unwrap()]).unwrap();
        assert_eq!(
            get(
                &db,
                "SELECT avg_value FROM metric_player WHERE player_id = pw_player_id('a') AND period_days = 30"
            ),
            3.0
        );
        assert_eq!(
            get(
                &db,
                "SELECT stddev FROM metric_player WHERE player_id = pw_player_id('a') AND period_days = 30"
            ),
            1.0
        );
        assert_eq!(
            get(
                &db,
                "SELECT stddev FROM metric_player WHERE player_id = pw_player_id('b') AND period_days = 30"
            ),
            0.0
        );
        // nobody has 3 games: no reference, no percentile
        assert_eq!(
            get(&db, "SELECT count(*)::DOUBLE FROM player_percentiles"),
            0.0
        );
        assert_eq!(
            get(
                &db,
                "SELECT coalesce(max(total), 0)::DOUBLE FROM metric_reference"
            ),
            0.0
        );
    }

    #[test]
    fn no_percentile_under_the_minimum_games() {
        let db = db();
        // 30 days: a and b have 3 games, c has 2
        db.with(|c| Ok(c.execute_batch("SET VARIABLE percentile_min_games = 3")?))
            .unwrap();
        build(&db, &[parse_metric("m", "SELECT pw_player_id(puuid) AS player_id, pw_match_key(match_id) AS match_key, role, value FROM (VALUES ('a','EUW1_1','JUNGLE',10.0),('a','EUW1_2','JUNGLE',20.0),('a','EUW1_3','JUNGLE',40.0),('b','EUW1_1','JUNGLE',1.0),('b','EUW1_2','JUNGLE',3.0),('b','EUW1_4','JUNGLE',100.0),('c','EUW1_4','JUNGLE',500.0),('c','EUW1_5','JUNGLE',700.0)) t(puuid, match_id, role, value)").unwrap()]).unwrap();
        // c's average is the highest, but 2 games are under the minimum
        assert_eq!(
            get(
                &db,
                "SELECT count(*)::DOUBLE FROM player_percentiles WHERE player_id = pw_player_id('c')"
            ),
            0.0
        );
        assert_eq!(
            get(
                &db,
                "SELECT count(*)::DOUBLE FROM metric_player WHERE player_id = pw_player_id('c')"
            ),
            1.0
        );
        assert_eq!(
            get(
                &db,
                "SELECT count(tenths[1])::DOUBLE FROM player_percentiles WHERE player_id = pw_player_id('a')"
            ),
            2.0,
            "7 and 30 days"
        );
        // and it is absent from the percentiles the list reads
        assert_eq!(
            get(
                &db,
                "SELECT count(*)::DOUBLE FROM player_percentiles WHERE player_id = pw_player_id('c')"
            ),
            0.0
        );
        assert_eq!(
            get(
                &db,
                "SELECT count(*)::DOUBLE FROM player_percentiles WHERE player_id = pw_player_id('a')"
            ),
            2.0
        );
    }

    #[test]
    fn a_slow_step_is_reported_against_its_median() {
        let db = memory_db();
        let run = |model: &str, outcome: &'static str, ms: f64| Run {
            model: model.into(),
            outcome,
            ms,
            rows: Some(1),
        };
        // no history: nothing to compare with
        assert!(record_runs(&db, &[run("x", "full", 9000.0)])
            .unwrap()
            .is_empty());
        for _ in 0..4 {
            record_runs(
                &db,
                &[run("x", "full", 1000.0), run("x", "appended", 100.0)],
            )
            .unwrap();
        }
        // the median of the full passes is 1 s (the 9 s one counts for one of five)
        assert!(record_runs(&db, &[run("x", "full", 1900.0)])
            .unwrap()
            .is_empty());
        let warned = record_runs(&db, &[run("x", "full", 2600.0)]).unwrap();
        assert_eq!(warned.len(), 1);
        assert!(warned[0].contains("x took 2.6 s"), "{}", warned[0]);
        // an incremental pass is only compared with the incremental ones, and a tiny step is never reported
        assert!(record_runs(&db, &[run("x", "appended", 150.0)])
            .unwrap()
            .is_empty());
        assert!(record_runs(&db, &[run("y", "full", 50.0)])
            .unwrap()
            .is_empty());
        let n: f64 = get(
            &db,
            "SELECT count(*)::DOUBLE FROM _run_stats WHERE model = 'x'",
        );
        assert_eq!(n, 1.0 + 8.0 + 2.0 + 1.0);
    }

    #[test]
    fn periods_come_from_the_params() {
        let db = memory_db();
        let read = |v: &str| {
            db.with(|c| {
                c.execute_batch(&format!("SET VARIABLE periods_days = {v}"))?;
                periods(c)
            })
        };
        assert_eq!(read("'30, 7,14'").unwrap(), vec![7, 14, 30]);
        assert_eq!(read("10").unwrap(), vec![10]);
        assert!(read("'x'").is_err());
        assert!(read("0").is_err());
        assert_eq!(memory_db().with(periods).unwrap(), DEFAULT_PERIODS.to_vec());
    }
}
