//! The schema as the routes see it: tables, metrics, ratings, periods, and JSON query helpers.
use super::http::{span, BadRequest};
use super::Period;
use anyhow::Result;
use duckdb::{params_from_iter, Connection};
use serde_json::{json, Map, Value};
use std::{
    cell::RefCell,
    collections::HashSet,
    sync::{Arc, OnceLock},
    time::Instant,
};

thread_local! {
    /// The schema as the request on this thread sees it (set by `blocking`; without it, loaded on each use).
    pub(super) static CATALOG: RefCell<Option<Arc<Catalog>>> = const { RefCell::new(None) };
}

/// What the routes keep asking the database about itself: it only changes when the transform has run.
pub(super) struct Catalog {
    pub(super) tables: HashSet<String>,
    /// `(metric, player grain)`, by metric name.
    pub(super) metrics: Vec<(String, bool)>,
    /// The match-grain `featured` metrics, sorted by name.
    pub(super) featured: Vec<String>,
    /// Rating names, the default one first (`overall` if there is one).
    pub(super) ratings: Vec<String>,
    periods: Vec<u32>,
    pub(super) rating_min_games: i64,
    metrics_json: OnceLock<Value>,
    categories_json: OnceLock<Value>,
    ratings_json: OnceLock<Value>,
}

impl Catalog {
    pub(super) fn load(conn: &Connection) -> Result<Self> {
        let rows = |sql: &str| -> Result<Vec<String>> {
            let mut stmt = conn.prepare(sql)?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<_, _>>()?;
            Ok(rows)
        };
        let tables: HashSet<String> = rows("SELECT table_name FROM duckdb_tables()")?
            .into_iter()
            .collect();
        let has = |t: &str| tables.contains(t);
        let metrics = if has("metric_catalog") {
            rows("SELECT metric || chr(9) || (grain = 'player')::VARCHAR FROM metric_catalog ORDER BY metric")?
                .into_iter()
                .map(|r| {
                    let (m, g) = r.split_once('\t').unwrap_or((&r, "false"));
                    (m.to_string(), g == "true")
                })
                .collect()
        } else {
            vec![]
        };
        let featured = if has("metric_catalog") {
            rows("SELECT metric FROM metric_catalog WHERE featured AND grain = 'match' ORDER BY metric")?
        } else {
            vec![]
        };
        let ratings = if has("rating_catalog") {
            rows("SELECT rating FROM rating_catalog ORDER BY rating = 'overall' DESC, rating")?
        } else {
            vec![]
        };
        let periods = if has("metric_periods") {
            let mut stmt =
                conn.prepare("SELECT period_days FROM metric_periods ORDER BY period_days")?;
            let all = stmt
                .query_map([], |r| r.get::<_, u32>(0))?
                .collect::<Result<_, _>>()?;
            all
        } else {
            vec![]
        };
        let rating_min_games = if has("rating_settings") {
            conn.query_row("SELECT min_games FROM rating_settings", [], |r| r.get(0))?
        } else {
            3
        };
        Ok(Catalog {
            tables,
            metrics,
            featured,
            ratings,
            periods,
            rating_min_games,
            metrics_json: OnceLock::new(),
            categories_json: OnceLock::new(),
            ratings_json: OnceLock::new(),
        })
    }
}

pub(super) fn catalog(conn: &Connection) -> Result<Arc<Catalog>> {
    match CATALOG.with(|k| k.borrow().clone()) {
        Some(c) => Ok(c),
        None => Ok(Arc::new(Catalog::load(conn)?)),
    }
}

pub(super) fn has_table(conn: &Connection, name: &str) -> Result<bool> {
    Ok(catalog(conn)?.tables.contains(name))
}

/// Runs `sql` and returns each row as a JSON object.
pub(super) fn query_json(conn: &Connection, sql: &str, args: &[String]) -> Result<Vec<Value>> {
    let t = Instant::now();
    let mut stmt = conn.prepare(&format!("SELECT to_json(t)::VARCHAR FROM ({sql}) t"))?;
    let rows = stmt.query_map(params_from_iter(args.iter()), |r| r.get::<_, String>(0))?;
    let out = rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect();
    span(describe(sql), t);
    out
}

/// A short label for a query in logs and `Server-Timing`: the first table it reads.
fn describe(sql: &str) -> String {
    let mut words = sql.split_whitespace();
    while let Some(w) = words.next() {
        if w.eq_ignore_ascii_case("from") {
            if let Some(t) = words.next() {
                return t
                    .trim_matches(|c| c == '(' || c == ')' || c == ',')
                    .to_string();
            }
        }
    }
    sql.split_whitespace().take(3).collect::<Vec<_>>().join(" ")
}

pub(super) fn placeholders(n: usize) -> String {
    (0..n).map(|_| "?").collect::<Vec<_>>().join(", ")
}

pub(super) fn nonempty(s: &Option<String>) -> Option<&str> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

/// The requested period (default: the longest). Without computed metrics, a period with no bound.
pub(super) fn period(conn: &Connection, requested: Option<&str>) -> Result<Period> {
    let requested = requested.map(str::trim).filter(|s| !s.is_empty());
    let cat = catalog(conn)?;
    let all = &cat.periods;
    let Some(&longest) = all.last() else {
        return Ok(Period {
            days: 0,
            longest: 0,
        });
    };
    let days = match requested {
        None => longest,
        Some(s) => s
            .parse::<u32>()
            .ok()
            .filter(|d| all.contains(d))
            .ok_or_else(|| BadRequest(format!("unknown period {s:?}, expected one of {all:?}")))?,
    };
    Ok(Period { days, longest })
}

/// Everything the period views read has been computed.
pub(super) fn built(conn: &Connection) -> Result<bool> {
    let cat = catalog(conn)?;
    Ok([
        "players",
        "player_games",
        "player_period",
        "metric_catalog",
        "metric_player",
        "player_percentiles",
        "player_champion_metric",
        "metric_reference",
        "metric_values",
    ]
    .iter()
    .all(|t| cat.tables.contains(*t)))
}

pub fn metric_catalog(conn: &Connection) -> Result<Value> {
    let cat = catalog(conn)?;
    if let Some(v) = cat.metrics_json.get() {
        return Ok(v.clone());
    }
    let v = if cat.tables.contains("metric_catalog") {
        let mut out = query_json(
            conn,
            "SELECT metric, label, short, description, unit, category, grain, direction, featured FROM metric_catalog ORDER BY metric",
            &[],
        )?;
        attach_i18n(
            conn,
            &cat,
            "metric_i18n",
            "metric",
            "label, short, description",
            &mut out,
        )?;
        Value::Array(out)
    } else {
        json!([])
    };
    Ok(cat.metrics_json.get_or_init(|| v).clone())
}

/// `GET /api/categories`: `[ { id, label, i18n? } ]`, in display order (`metrics/categories.toml`).
pub fn category_catalog(conn: &Connection) -> Result<Value> {
    let cat = catalog(conn)?;
    if let Some(v) = cat.categories_json.get() {
        return Ok(v.clone());
    }
    let v = if cat.tables.contains("category_catalog") {
        let mut out = query_json(
            conn,
            "SELECT category, label FROM category_catalog ORDER BY position",
            &[],
        )?;
        attach_i18n(conn, &cat, "category_i18n", "category", "label", &mut out)?;
        for row in &mut out {
            if let Some(o) = row.as_object_mut() {
                if let Some(id) = o.remove("category") {
                    o.insert("id".into(), id);
                }
            }
        }
        Value::Array(out)
    } else {
        json!([])
    };
    Ok(cat.categories_json.get_or_init(|| v).clone())
}

/// Adds `i18n: { lang: { <fields> } }` to every row of a catalog (`key`: its name column): the texts in the other
/// languages, which the front end picks from (`label` and co. stay the default language).
fn attach_i18n(
    conn: &Connection,
    cat: &Catalog,
    table: &str,
    key: &str,
    fields: &str,
    rows: &mut [Value],
) -> Result<()> {
    if !cat.tables.contains(table) {
        return Ok(());
    }
    let texts = query_json(
        conn,
        &format!("SELECT {key}, lang, {fields} FROM {table} ORDER BY {key}, lang"),
        &[],
    )?;
    for row in rows.iter_mut() {
        let mut langs = Map::new();
        for t in texts.iter().filter(|t| t[key] == row[key]) {
            let mut fields = Map::new();
            for (k, v) in t.as_object().into_iter().flatten() {
                if k != key && k != "lang" {
                    fields.insert(k.clone(), v.clone());
                }
            }
            if let Some(lang) = t["lang"].as_str() {
                langs.insert(lang.to_string(), Value::Object(fields));
            }
        }
        if !langs.is_empty() {
            row["i18n"] = Value::Object(langs);
        }
    }
    Ok(())
}

/// `GET /api/ratings`: `[ { rating, label, description, weights } ]`, with `weights` =
/// `{ common: {metric: weight}, roles: {ROLE: {metric: weight}} }` (a role's weights are complete).
pub fn rating_catalog(conn: &Connection) -> Result<Value> {
    let cat = catalog(conn)?;
    if let Some(v) = cat.ratings_json.get() {
        return Ok(v.clone());
    }
    if !cat.tables.contains("rating_catalog") {
        return Ok(json!([]));
    }
    let mut out = query_json(
        conn,
        "SELECT rating, label, description FROM rating_catalog ORDER BY rating",
        &[],
    )?;
    attach_i18n(
        conn,
        &cat,
        "rating_i18n",
        "rating",
        "label, description",
        &mut out,
    )?;
    let weights = query_json(
        conn,
        "SELECT rating, role, metric, weight FROM rating_weights ORDER BY rating, role NULLS FIRST, metric",
        &[],
    )?;
    for r in &mut out {
        let mut common = Map::new();
        let mut roles: Map<String, Value> = Map::new();
        for w in weights.iter().filter(|w| w["rating"] == r["rating"]) {
            let Some(metric) = w["metric"].as_str() else {
                continue;
            };
            match w["role"].as_str() {
                None => {
                    common.insert(metric.to_string(), w["weight"].clone());
                }
                Some(role) => {
                    if let Value::Object(m) =
                        roles.entry(role.to_string()).or_insert_with(|| json!({}))
                    {
                        m.insert(metric.to_string(), w["weight"].clone());
                    }
                }
            }
        }
        r["weights"] = json!({ "common": common, "roles": roles });
    }
    Ok(cat.ratings_json.get_or_init(|| Value::Array(out)).clone())
}

/// The rating `champion=` uses when no `sort=rating:<name>` names one: `overall` if there is one, else the first.
pub(super) fn default_rating(conn: &Connection) -> Result<Option<String>> {
    Ok(catalog(conn)?.ratings.first().cloned())
}
