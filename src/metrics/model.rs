//! The metric model and its parsing: headers, translations, catalog metadata and loading metric files.

use anyhow::{bail, Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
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
