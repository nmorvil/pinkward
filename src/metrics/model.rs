//! The metric model and its parsing: headers, translations, catalog metadata and loading metric files.

use crate::texts::{
    i18n_dir, load_categories, load_translations, Category, Translations, CATEGORIES_FILE,
};
use anyhow::{bail, Context, Result};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, Clone, PartialEq)]
pub struct Metric {
    pub name: String,
    pub label: String,
    /// Abbreviated label for tables and charts (`-- short:`, default: the label).
    pub short: String,
    pub description: String,
    /// Other languages, from `i18n/<lang>.toml` (`[metrics.<name>]`). Every field is already completed with the
    /// default text, so a reader never has to fall back.
    pub i18n: BTreeMap<String, Translation>,
    pub direction: Direction,
    pub unit: String,
    /// One of `metrics/categories.toml`.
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

/// The SQL with the lines that only name the metric (`label`, `short`, `description`) left out: a text fixed does
/// not recompute the metric.
pub(super) fn computed_sql(sql: &str) -> String {
    let mut in_header = true;
    sql.lines()
        .filter(|line| {
            let Some(rest) = line.trim().strip_prefix("--") else {
                in_header = false;
                return true;
            };
            let key = rest.split_once(':').map(|(k, _)| k.trim().to_lowercase());
            !(in_header
                && key.is_some_and(|k| ["label", "short", "description"].contains(&k.as_str())))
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
    if let Some(key) = h.keys().find(|k| k.contains('.')) {
        bail!("metric {name}: header {key:?}: translations go in i18n/<lang>.toml, under [metrics.{name}]");
    }
    let category = h
        .get("category")
        .map(|c| c.to_lowercase())
        .unwrap_or_default();
    let grain = match h.get("grain").map(|s| s.to_lowercase()).as_deref() {
        None | Some("match") => Grain::Match,
        Some("player") => Grain::Player,
        Some(other) => bail!("metric {name}: grain must be match or player, got {other:?}"),
    };
    let label = h.get("label").cloned().unwrap_or_else(|| name.to_string());
    let short = h.get("short").cloned().unwrap_or_else(|| label.clone());
    let description = h.get("description").cloned().unwrap_or_default();
    Ok(Metric {
        name: name.to_string(),
        short,
        label,
        description,
        i18n: BTreeMap::new(),
        direction,
        unit: h.get("unit").cloned().unwrap_or_default(),
        category,
        grain,
        featured,
        sql: sql.to_string(),
    })
}

/// The texts of a metric in each language, every field completed with the English text.
pub(super) fn translate(m: &Metric, translations: &Translations) -> BTreeMap<String, Translation> {
    translations
        .iter()
        .filter_map(|(lang, l)| {
            let t = l.metrics.get(&m.name)?;
            let label = t.label.clone().unwrap_or_else(|| m.label.clone());
            // A translated label stands in for the short form when the metric has no short form of its own.
            let short = t.short.clone().unwrap_or_else(|| {
                if m.short == m.label {
                    label.clone()
                } else {
                    m.short.clone()
                }
            });
            let description = t
                .description
                .clone()
                .unwrap_or_else(|| m.description.clone());
            Some((
                lang.clone(),
                Translation {
                    label,
                    short,
                    description,
                },
            ))
        })
        .collect()
}

/// The metrics of `metrics/*.sql`, the categories of `metrics/categories.toml`, and the translations of
/// `i18n/` (next to `metrics/`) applied to them. No folder: nothing.
pub fn load_catalog(dir: &Path) -> Result<(Vec<Metric>, Vec<Category>, Translations)> {
    if !dir.is_dir() {
        return Ok(Default::default());
    }
    let translations = load_translations(&i18n_dir(dir))?;
    let categories = load_categories(dir, &translations)?;
    let mut files: Vec<_> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "sql"))
        .collect();
    files.sort();
    let metrics = files
        .iter()
        .map(|p| {
            let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            let sql =
                std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
            let mut m = parse_metric(name, &sql).with_context(|| p.display().to_string())?;
            if !categories.iter().any(|c| c.id == m.category) {
                bail!(
                    "{}: category {:?} is not in metrics/{CATEGORIES_FILE} ({})",
                    p.display(),
                    m.category,
                    categories
                        .iter()
                        .map(|c| c.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            m.i18n = translate(&m, &translations);
            Ok(m)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((metrics, categories, translations))
}
