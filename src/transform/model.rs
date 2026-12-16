//! Model files: header directives, SQL references, discovery and dependency order.

use crate::metrics;
use anyhow::{bail, Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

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

/// The `[params]` a SQL text reads: the names of its `getvariable('x')` (comments left out).
pub(crate) fn variables(sql: &str) -> BTreeSet<String> {
    let code = strip_sql(sql, false);
    // ASCII lowercasing keeps the byte offsets, so the name is read from the code as written.
    let lower = code.to_ascii_lowercase();
    let mut out = BTreeSet::new();
    let mut at = 0;
    while let Some(p) = lower[at..].find("getvariable(") {
        at += p + "getvariable(".len();
        let arg = code[at..].trim_start();
        if let Some(arg) = arg.strip_prefix('\'') {
            out.insert(arg.chars().take_while(|&c| c != '\'').collect());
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
pub(super) fn direct_deps(models: &[Model]) -> Vec<BTreeSet<usize>> {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
