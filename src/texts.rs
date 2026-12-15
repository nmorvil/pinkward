//! What the interface names besides the metrics' own headers: the categories (`metrics/categories.toml`), and the
//! translations of categories, metrics and ratings, one file per language (`i18n/<lang>.toml`). The English text,
//! the reference, stays next to what it names; a translation missing from a language falls back to it.

use anyhow::{bail, Context, Result};
use duckdb::{params, Connection};
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path};

/// A group of metrics in the interface, in the order of `metrics/categories.toml`.
#[derive(Debug, Clone, PartialEq, Hash)]
pub struct Category {
    pub id: String,
    pub label: String,
    /// The label by language, every language of `i18n/` present (completed with `label`).
    pub i18n: BTreeMap<String, String>,
}

/// The texts of one metric or rating in one language; an absent field falls back to the English text.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Texts {
    pub label: Option<String>,
    pub short: Option<String>,
    pub description: Option<String>,
}

/// One `i18n/<lang>.toml`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Language {
    #[serde(default)]
    pub categories: BTreeMap<String, String>,
    #[serde(default)]
    pub metrics: BTreeMap<String, Texts>,
    #[serde(default)]
    pub ratings: BTreeMap<String, Texts>,
}

/// Every language of `i18n/`, by language tag (the file name, lower case: `fr`, `pt-br`).
pub type Translations = BTreeMap<String, Language>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CategoriesFile {
    #[serde(default)]
    category: Vec<CategoryEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CategoryEntry {
    id: String,
    label: String,
}

pub const CATEGORIES_FILE: &str = "categories.toml";

/// The `i18n/` folder of a project, next to `metrics/`.
pub fn i18n_dir(metrics_dir: &Path) -> std::path::PathBuf {
    metrics_dir.with_file_name("i18n")
}

fn is_lang(tag: &str) -> bool {
    !tag.is_empty() && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Reads `i18n/*.toml`. No folder: no translation.
pub fn load_translations(dir: &Path) -> Result<Translations> {
    let mut out = Translations::new();
    if !dir.is_dir() {
        return Ok(out);
    }
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_none_or(|x| x != "toml") {
            continue;
        }
        let tag = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_lowercase();
        if !is_lang(&tag) {
            bail!(
                "{}: the file name must be a language tag (fr, pt-br, ...)",
                path.display()
            );
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let lang: Language = toml::from_str(&text).with_context(|| path.display().to_string())?;
        out.insert(tag, lang);
    }
    Ok(out)
}

/// Reads `metrics/categories.toml` and translates it. No file: no category.
pub fn load_categories(metrics_dir: &Path, translations: &Translations) -> Result<Vec<Category>> {
    let path = metrics_dir.join(CATEGORIES_FILE);
    if !path.is_file() {
        return Ok(vec![]);
    }
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let file: CategoriesFile = toml::from_str(&text).with_context(|| path.display().to_string())?;
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::with_capacity(file.category.len());
    for c in file.category {
        let valid = !c.id.is_empty()
            && c.id
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_');
        if !valid {
            bail!(
                "{}: category id {:?} must be lower case letters, digits and _",
                path.display(),
                c.id
            );
        }
        if !seen.insert(c.id.clone()) {
            bail!("{}: category {:?} is listed twice", path.display(), c.id);
        }
        let i18n = translations
            .iter()
            .map(|(lang, l)| {
                (
                    lang.clone(),
                    l.categories
                        .get(&c.id)
                        .cloned()
                        .unwrap_or_else(|| c.label.clone()),
                )
            })
            .collect();
        out.push(Category {
            id: c.id,
            label: c.label,
            i18n,
        });
    }
    Ok(out)
}

/// Translations that name nothing: an unknown category, metric or rating, a field a rating has not.
pub fn unknown_entries(
    translations: &Translations,
    categories: &[&str],
    metrics: &[&str],
    ratings: &[&str],
) -> Vec<String> {
    let mut out = vec![];
    for (lang, l) in translations {
        let file = format!("i18n/{lang}.toml");
        out.extend(
            l.categories
                .keys()
                .filter(|k| !categories.contains(&k.as_str()))
                .map(|k| format!("{file}: unknown category {k:?}")),
        );
        out.extend(
            l.metrics
                .keys()
                .filter(|k| !metrics.contains(&k.as_str()))
                .map(|k| format!("{file}: unknown metric {k:?}")),
        );
        for (name, t) in &l.ratings {
            if !ratings.contains(&name.as_str()) {
                out.push(format!("{file}: unknown rating {name:?}"));
            } else if t.short.is_some() {
                out.push(format!(
                    "{file}: rating {name:?} has no short label (label and description only)"
                ));
            }
        }
    }
    out
}

/// Writes the categories for the API (`category_catalog`, `category_i18n`), only when they changed.
pub fn write_categories(conn: &Connection, categories: &[Category]) -> Result<()> {
    let sig = crate::metrics::hash_of(categories);
    let state = crate::metrics::state_read(conn);
    let exist = crate::transform::table_exists(conn, "category_catalog")?
        && crate::transform::table_exists(conn, "category_i18n")?;
    if exist && state.get("categories") == Some(&sig) {
        return Ok(());
    }
    conn.execute_batch(
        "CREATE OR REPLACE TABLE category_catalog(category VARCHAR, label VARCHAR, position INTEGER);
         CREATE OR REPLACE TABLE category_i18n(category VARCHAR, lang VARCHAR, label VARCHAR);",
    )?;
    let mut app = conn.appender("category_catalog")?;
    for (i, c) in categories.iter().enumerate() {
        app.append_row(params![c.id, c.label, i as i32])?;
    }
    app.flush()?;
    let mut app = conn.appender("category_i18n")?;
    for c in categories {
        for (lang, label) in &c.i18n {
            app.append_row(params![c.id, lang, label])?;
        }
    }
    app.flush()?;
    crate::metrics::state_write(conn, "categories", &sig)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn langs(fr: &str) -> Translations {
        BTreeMap::from([("fr".to_string(), toml::from_str(fr).unwrap())])
    }

    #[test]
    fn categories_keep_their_order_and_fall_back_to_english() {
        let dir = std::env::temp_dir().join(format!("pinkward-texts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(CATEGORIES_FILE),
            "[[category]]\nid = \"lane\"\nlabel = \"Lane\"\n[[category]]\nid = \"draft\"\nlabel = \"Draft\"\n",
        )
        .unwrap();
        let cats = load_categories(&dir, &langs("[categories]\ndraft = \"Draft FR\"\n")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            cats.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["lane", "draft"]
        );
        assert_eq!(cats[0].i18n["fr"], "Lane");
        assert_eq!(cats[1].i18n["fr"], "Draft FR");
    }

    #[test]
    fn a_translation_must_name_something() {
        let t = langs("[categories]\nlanee = \"x\"\n[metrics.kda]\nlabel = \"KDA\"\n[metrics.kdaa]\nlabel = \"x\"\n[ratings.r]\nshort = \"x\"\n");
        let found = unknown_entries(&t, &["lane"], &["kda"], &["r"]);
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(toml::from_str::<Language>("[metrics.kda]\nlabell = \"x\"\n").is_err());
    }
}
