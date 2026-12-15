//! `pinkward check`: reads every `transforms/**/*.sql`, `metrics/*.sql` and `ratings/*.toml` and refuses what the
//! engine would refuse late, or worse, accept silently (a mistyped header is ignored by the header parser), with
//! the file and the line. It computes nothing and opens no database: it takes milliseconds, and `transform` runs it
//! at the start of every pass.

use crate::{
    flatten::DEFS,
    metrics, ratings,
    transform::{references, strip_sql},
};
use anyhow::{bail, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::{Path, PathBuf},
};

const METRIC_KEYS: [&str; 9] = [
    "label",
    "short",
    "description",
    "direction",
    "unit",
    "category",
    "featured",
    "grain",
    "higher_is_better",
];
const MODEL_KEYS: [&str; 9] = [
    "materialized",
    "unique_key",
    "threads",
    "fit",
    "target",
    "keys",
    "l2",
    "max_rows",
    "refit_growth",
];
const FIT_ONLY_KEYS: [&str; 5] = ["target", "keys", "l2", "max_rows", "refit_growth"];
const ROLES: [&str; 5] = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY"];
/// Tables the engine writes itself: a model of that name would be overwritten, or overwrite them.
const RESERVED: [&str; 16] = [
    "metric_catalog",
    "metric_values",
    "metric_player",
    "metric_reference",
    "player_champion_metric",
    "player_champion_games",
    "player_list",
    "player_champion_percentiles",
    "metric_periods",
    "player_games",
    "player_percentiles",
    "player_period",
    "player_rating",
    "rating_catalog",
    "rating_weights",
    "rating_settings",
];
const RESERVED_PREFIXES: [&str; 2] = ["riot_", "_state_"];

#[derive(Debug, PartialEq)]
pub struct Problem {
    pub file: PathBuf,
    /// 1-based; 0 when the problem is about the whole file
    pub line: usize,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "{}: {}", self.file.display(), self.message)
        } else {
            write!(f, "{}:{}: {}", self.file.display(), self.line, self.message)
        }
    }
}

/// What was read, for the summary line.
#[derive(Debug, Default)]
pub struct Report {
    pub models: usize,
    pub metrics: usize,
    pub ratings: usize,
    pub problems: Vec<Problem>,
}

struct Source {
    /// Path as shown in messages (relative to the root)
    shown: PathBuf,
    name: String,
    text: String,
}

struct Out<'a> {
    file: &'a Path,
    problems: &'a mut Vec<Problem>,
}

impl Out<'_> {
    fn at(&mut self, line: usize, message: impl Into<String>) {
        self.problems.push(Problem {
            file: self.file.to_path_buf(),
            line,
            message: message.into(),
        });
    }
}

struct Header {
    line: usize,
    key: String,
    value: String,
}

/// The leading `-- key: value` lines (what `metrics::parse_header` reads). A comment whose text before the first
/// colon is not a single lowercase word (`-- Gold lead of each team: ...`) is prose, not a header.
fn headers(sql: &str) -> Vec<Header> {
    let mut out = vec![];
    for (i, line) in sql.lines().enumerate() {
        let Some(rest) = line.trim().strip_prefix("--") else {
            break;
        };
        let Some((k, v)) = rest.split_once(':') else {
            continue;
        };
        let key = k.trim().to_lowercase();
        let single_word = !key.is_empty()
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
        if single_word && !k.trim().contains(' ') {
            out.push(Header {
                line: i + 1,
                key,
                value: v.trim().to_string(),
            });
        }
    }
    out
}

fn check_keys(hs: &[Header], known: &[&str], out: &mut Out) {
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for h in hs {
        let translated = h
            .key
            .split_once('.')
            .is_some_and(|(b, _)| ["label", "short", "description"].contains(&b));
        if translated {
            out.at(
                h.line,
                format!(
                    "`{}`: translations go in i18n/<lang>.toml (see docs/GUIDE.md)",
                    h.key
                ),
            );
        } else if !known.contains(&h.key.as_str()) {
            out.at(
                h.line,
                format!(
                    "unknown header `{}`; expected one of {}. If this line is prose, do not put a colon after its first word",
                    h.key,
                    known.join(", ")
                ),
            );
        } else if let Some(first) = seen.insert(h.key.as_str(), h.line) {
            out.at(
                h.line,
                format!("header `{}` is already set on line {first}", h.key),
            );
        }
    }
}

fn get<'a>(hs: &'a [Header], key: &str) -> Option<&'a Header> {
    hs.iter().find(|h| h.key == key)
}

/// Source text of a line without its `--` comment (quotes respected).
fn code_of(line: &str) -> &str {
    let mut quoted = false;
    let b = line.as_bytes();
    for i in 0..b.len() {
        match b[i] {
            b'\'' => quoted = !quoted,
            b'-' if !quoted && b.get(i + 1) == Some(&b'-') => return &line[..i],
            _ => {}
        }
    }
    line
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `SELECT *`, `SELECT t.*`, `SELECT a, *`: column names cannot be checked against the text.
fn has_wildcard(sql: &str) -> bool {
    let flat = strip_sql(sql, true)
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    ["select *", "select distinct *", ", *", ".*"]
        .iter()
        .any(|p| flat.contains(p))
}

fn has_word(text: &str, word: &str) -> bool {
    let lower = text.to_lowercase();
    let mut from = 0;
    while let Some(p) = lower[from..].find(word) {
        let s = from + p;
        let e = s + word.len();
        let before = lower[..s].chars().next_back();
        let after = lower[e..].chars().next();
        if !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char) {
            return true;
        }
        from = e;
    }
    false
}

/// First line (1-based) of the code that holds `word`; 0 if none.
fn line_of_word(sql: &str, word: &str) -> usize {
    sql.lines()
        .position(|l| has_word(code_of(l), &word.to_lowercase()))
        .map_or(0, |i| i + 1)
}

/// First line of the code (the end of the header block).
fn body_line(sql: &str) -> usize {
    sql.lines()
        .position(|l| !l.trim().is_empty() && !l.trim().starts_with("--"))
        .map_or(1, |i| i + 1)
}

fn words(sql: &str) -> BTreeSet<String> {
    strip_sql(sql, true)
        .split(|c: char| !is_word_char(c))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// `riot_*` tables read by a `FROM` or a `JOIN` that do not exist, and `getvariable('x')` with no `x` in
/// `[params]`.
fn check_references(sql: &str, params: Option<&BTreeMap<String, toml::Value>>, out: &mut Out) {
    let stripped = strip_sql(sql, true);
    let tokens: Vec<String> = stripped
        .split(|c: char| !is_word_char(c))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let mut reported = BTreeSet::new();
    for w in tokens.windows(2) {
        let table = &w[1];
        if (w[0] == "from" || w[0] == "join")
            && table.starts_with("riot_")
            && !DEFS.iter().any(|d| d.name == table)
            && reported.insert(table.clone())
        {
            let names: Vec<&str> = DEFS.iter().map(|d| d.name).collect();
            out.at(
                line_of_word(sql, table),
                format!("unknown flat table `{table}` (known: {})", names.join(", ")),
            );
        }
    }
    let Some(params) = params else {
        return;
    };
    for (i, line) in sql.lines().enumerate() {
        let code = code_of(line);
        let mut rest = code;
        while let Some(p) = rest.find("getvariable(") {
            rest = &rest[p + "getvariable(".len()..];
            let arg = rest.trim_start();
            let Some(arg) = arg.strip_prefix('\'') else {
                continue;
            };
            let name: String = arg.chars().take_while(|&c| c != '\'').collect();
            if !params.contains_key(&name) && !name.starts_with("pw_") {
                out.at(
                    i + 1,
                    format!("`getvariable('{name}')`: no `{name}` in [params] of pinkward.toml"),
                );
            }
        }
    }
}

fn read_sources(
    dir: &Path,
    root: &Path,
    recursive: bool,
    ext: &str,
) -> Vec<(Source, Option<String>)> {
    // (source, read error)
    fn walk(dir: &Path, recursive: bool, ext: &str, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for p in rd.filter_map(|e| e.ok().map(|e| e.path())) {
            if p.is_dir() {
                if recursive {
                    walk(&p, recursive, ext, out);
                } else {
                    out.push(p);
                }
            } else if p.extension().is_some_and(|x| x == ext) {
                out.push(p);
            }
        }
    }
    let mut files = vec![];
    walk(dir, recursive, ext, &mut files);
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let shown = p.strip_prefix(root).unwrap_or(&p).to_path_buf();
            let name = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            match std::fs::read_to_string(&p) {
                Ok(text) => (Source { shown, name, text }, None),
                Err(e) => (
                    Source {
                        shown,
                        name,
                        text: String::new(),
                    },
                    Some(e.to_string()),
                ),
            }
        })
        .collect()
}

fn check_names(sources: &[Source], kind: &str, problems: &mut Vec<Problem>) {
    let mut seen: BTreeMap<String, &Path> = BTreeMap::new();
    for s in sources {
        if let Some(other) = seen.insert(s.name.to_lowercase(), &s.shown) {
            problems.push(Problem {
                file: s.shown.clone(),
                line: 0,
                message: format!(
                    "two {kind} are named `{}` (names are compared without case): {} and {}",
                    s.name,
                    other.display(),
                    s.shown.display()
                ),
            });
        }
    }
}

fn check_metric(
    s: &Source,
    params: Option<&BTreeMap<String, toml::Value>>,
    categories: &[&str],
    problems: &mut Vec<Problem>,
) {
    let mut out = Out {
        file: &s.shown,
        problems,
    };
    let hs = headers(&s.text);
    let before = out.problems.len();
    check_keys(&hs, &METRIC_KEYS, &mut out);
    let enum_of = |key: &str, allowed: &[&str], out: &mut Out| {
        if let Some(h) = get(&hs, key) {
            if !allowed.contains(&h.value.to_lowercase().as_str()) {
                out.at(
                    h.line,
                    format!("`{key}: {}` must be one of {}", h.value, allowed.join(", ")),
                );
            }
        }
    };
    enum_of("direction", &["higher", "lower", "none"], &mut out);
    enum_of("category", categories, &mut out);
    if get(&hs, "category").is_none() {
        out.at(
            1,
            format!("`category` is required (one of {})", categories.join(", ")),
        );
    }
    enum_of("grain", &["match", "player"], &mut out);
    enum_of("featured", &["true", "false"], &mut out);
    enum_of("higher_is_better", &["true", "false"], &mut out);
    for key in ["label", "short"] {
        if get(&hs, key).is_some_and(|h| h.value.is_empty()) {
            out.at(
                get(&hs, key).map_or(0, |h| h.line),
                format!("`{key}` is empty"),
            );
        }
    }
    if body_line(&s.text) > s.text.lines().count() || strip_sql(&s.text, true).trim().is_empty() {
        out.at(0, "the file has no query");
    } else {
        let w = words(&s.text);
        let grain = get(&hs, "grain").map_or("match", |h| h.value.as_str());
        let mut needed = vec!["player_id", "role", "value"];
        needed.push(if grain.eq_ignore_ascii_case("player") {
            "games"
        } else {
            "match_key"
        });
        let wildcard = has_wildcard(&s.text);
        let missing: Vec<&str> = if wildcard {
            vec![]
        } else {
            needed.iter().copied().filter(|c| !w.contains(*c)).collect()
        };
        if !missing.is_empty() {
            out.at(
                body_line(&s.text),
                format!(
                    "the query never mentions {}: a {grain}-grain metric returns player_id, {}role and value{}",
                    missing.join(", "),
                    if grain == "player" { "" } else { "match_key, " },
                    if grain == "player" { ", games" } else { "" }
                ),
            );
        }
        check_references(&s.text, params, &mut out);
    }
    // The engine's own parser is the last word: whatever it refuses and we did not see is reported too.
    if out.problems.len() == before {
        if let Err(e) = metrics::parse_metric(&s.name, &s.text) {
            out.at(0, format!("{e:#}"));
        }
    }
}

fn check_model(
    s: &Source,
    params: Option<&BTreeMap<String, toml::Value>>,
    problems: &mut Vec<Problem>,
) {
    let mut out = Out {
        file: &s.shown,
        problems,
    };
    let name = s.name.to_lowercase();
    if name.is_empty()
        || name.starts_with(|c: char| c.is_ascii_digit())
        || !name.chars().all(is_word_char)
    {
        out.at(
            0,
            format!(
                "`{}` is not a valid table name (letters, digits and _, not starting with a digit)",
                s.name
            ),
        );
    }
    if RESERVED.contains(&name.as_str()) || RESERVED_PREFIXES.iter().any(|p| name.starts_with(p)) {
        out.at(
            0,
            format!(
                "`{}` is a table the engine writes itself; pick another name",
                s.name
            ),
        );
    }
    let hs = headers(&s.text);
    check_keys(&hs, &MODEL_KEYS, &mut out);
    let w = words(&s.text);
    let wildcard = has_wildcard(&s.text);
    let line_of = |key: &str| get(&hs, key).map_or(0, |h| h.line);

    let view = match get(&hs, "materialized") {
        None => false,
        Some(h) => match h.value.to_lowercase().as_str() {
            "view" => true,
            "table" => false,
            _ => {
                out.at(
                    h.line,
                    format!("`materialized: {}` must be table or view", h.value),
                );
                false
            }
        },
    };
    let fit = get(&hs, "fit").is_some();
    if let Some(h) = get(&hs, "threads") {
        if !h.value.parse::<u32>().is_ok_and(|n| n > 0) {
            out.at(
                h.line,
                format!("`threads: {}` must be a whole number above 0", h.value),
            );
        }
    }
    if fit {
        if let Err(e) = crate::fit::spec(&s.text) {
            out.at(line_of("fit"), format!("{e:#}"));
        }
        if let Some(h) = get(&hs, "target") {
            if !wildcard && !w.contains(&h.value.to_lowercase()) {
                out.at(h.line, format!("`target: {}` is not in the query", h.value));
            }
        }
        if let Some(h) = get(&hs, "keys") {
            for c in h
                .value
                .split(',')
                .map(|c| c.trim().to_lowercase())
                .filter(|c| !c.is_empty())
            {
                if !wildcard && !w.contains(&c) {
                    out.at(
                        h.line,
                        format!("`keys:` names `{c}`, which is not in the query"),
                    );
                }
            }
        }
    } else {
        for key in FIT_ONLY_KEYS {
            if let Some(h) = get(&hs, key) {
                out.at(
                    h.line,
                    format!("`{key}` only applies with `-- fit: logistic`"),
                );
            }
        }
    }
    if let Some(h) = get(&hs, "unique_key") {
        let k = h.value.to_lowercase();
        if k.is_empty() || !k.chars().all(is_word_char) {
            out.at(
                h.line,
                format!("`unique_key: {}` must be a column name", h.value),
            );
        } else if !fit && !wildcard && !w.contains(&k) {
            out.at(
                h.line,
                format!(
                    "`unique_key: {k}` is not in the query: the model must return that column (or read it from a flat table)"
                ),
            );
        }
        if view {
            out.at(
                h.line,
                "a view cannot be incremental (`unique_key` with `materialized: view`)",
            );
        }
    }
    if view && fit {
        out.at(
            line_of("fit"),
            "a view cannot be fitted (`fit` with `materialized: view`)",
        );
    }
    if strip_sql(&s.text, true).trim().is_empty() {
        out.at(0, "the file has no query");
    } else {
        check_references(&s.text, params, &mut out);
    }
}

/// A cycle between models, as `a -> b -> a`, with the file and line of the first reference.
fn check_cycles(models: &[Source], problems: &mut Vec<Problem>) {
    let index: BTreeMap<String, usize> = models
        .iter()
        .enumerate()
        .map(|(i, m)| (m.name.to_lowercase(), i))
        .collect();
    let deps: Vec<Vec<usize>> = models
        .iter()
        .map(|m| {
            references(&m.text)
                .iter()
                .filter_map(|r| index.get(r).copied())
                .collect()
        })
        .collect();
    // 0 = new, 1 = on the current path, 2 = done
    let mut state = vec![0u8; models.len()];
    fn visit(
        i: usize,
        deps: &[Vec<usize>],
        state: &mut [u8],
        path: &mut Vec<usize>,
        found: &mut Vec<Vec<usize>>,
    ) {
        state[i] = 1;
        path.push(i);
        for &j in &deps[i] {
            match state[j] {
                0 => visit(j, deps, state, path, found),
                1 => {
                    let at = path.iter().position(|&p| p == j).unwrap_or(0);
                    found.push(path[at..].to_vec());
                }
                _ => {}
            }
        }
        path.pop();
        state[i] = 2;
    }
    let mut found = vec![];
    for i in 0..models.len() {
        if state[i] == 0 {
            visit(i, &deps, &mut state, &mut vec![], &mut found);
        }
    }
    for cycle in found {
        let first = cycle[0];
        let next = cycle.get(1).copied().unwrap_or(first);
        let names: Vec<&str> = cycle
            .iter()
            .chain(std::iter::once(&first))
            .map(|&i| models[i].name.as_str())
            .collect();
        problems.push(Problem {
            file: models[first].shown.clone(),
            line: line_of_word(&models[first].text, &models[next].name),
            message: format!("dependency cycle: {}", names.join(" -> ")),
        });
    }
}

/// 1-based line of a byte offset.
fn line_at(text: &str, offset: usize) -> usize {
    text[..offset.min(text.len())].matches('\n').count() + 1
}

/// Line of the `key = ...` assignment (bare or quoted) of a TOML file, searching from `from`.
fn toml_key_line(text: &str, key: &str, from: usize) -> usize {
    text.lines()
        .enumerate()
        .skip(from.saturating_sub(1))
        .find(|(_, l)| {
            let l = l.trim_start();
            l.strip_prefix(key)
                .or_else(|| l.strip_prefix(&format!("\"{key}\"")))
                .is_some_and(|r| r.trim_start().starts_with('='))
        })
        .map_or(0, |(i, _)| i + 1)
}

fn check_rating(s: &Source, metrics: &[metrics::Metric], problems: &mut Vec<Problem>) {
    let mut out = Out {
        file: &s.shown,
        problems,
    };
    let doc: toml::Table = match toml::from_str(&s.text) {
        Ok(d) => d,
        Err(e) => {
            let line = e.span().map_or(0, |sp| line_at(&s.text, sp.start));
            out.at(line, format!("not valid TOML: {}", e.message()));
            return;
        }
    };
    let before = out.problems.len();
    let table_line = |name: &str| {
        s.text
            .lines()
            .position(|l| l.trim().trim_matches(|c| c == '[' || c == ']').trim() == name)
            .map_or(0, |i| i + 1)
    };
    if let Some(toml::Value::Table(weights)) = doc.get("weights") {
        let check = |metric: &str, section_line: usize, out: &mut Out| match metrics
            .iter()
            .find(|m| m.name == metric)
        {
            None => out.at(
                toml_key_line(&s.text, metric, section_line),
                format!("unknown metric `{metric}` (there is no metrics/{metric}.sql)"),
            ),
            Some(m) if m.direction == metrics::Direction::None => out.at(
                toml_key_line(&s.text, metric, section_line),
                format!(
                    "metric `{metric}` has `direction: none` (no good side): it cannot be weighted"
                ),
            ),
            Some(_) => {}
        };
        for (key, v) in weights {
            if let toml::Value::Table(t) = v {
                let line = table_line(&format!("weights.{key}"));
                if !ROLES.contains(&key.to_uppercase().as_str()) {
                    out.at(
                        line,
                        format!(
                            "unknown role `{key}` (expected one of {})",
                            ROLES.join(", ")
                        ),
                    );
                }
                for metric in t.keys() {
                    check(metric, line, &mut out);
                }
            } else {
                check(key, table_line("weights"), &mut out);
            }
        }
    }
    // The engine's own parser is the last word (negative or non-numeric weight, only zeros, unknown top-level key).
    if out.problems.len() == before {
        if let Err(e) = ratings::parse_rating(&s.name, &s.text, metrics) {
            out.at(0, format!("{e:#}"));
        }
    }
}

/// Checks the project at `root` (the folder with `transforms/`, `metrics/`, `ratings/`). `params` are the
/// `[params]` of `pinkward.toml`: `None` skips the check of `getvariable()` names.
pub fn check_dir(root: &Path, params: Option<&BTreeMap<String, toml::Value>>) -> Report {
    let mut report = Report::default();
    let mut problems = vec![];
    let load = |dir: &str, recursive: bool, ext: &str, problems: &mut Vec<Problem>| {
        read_sources(&root.join(dir), root, recursive, ext)
            .into_iter()
            .filter_map(|(s, err)| match err {
                Some(e) => {
                    problems.push(Problem {
                        file: s.shown,
                        line: 0,
                        message: format!("cannot be read: {e}"),
                    });
                    None
                }
                None => Some(s),
            })
            .collect::<Vec<_>>()
    };

    let models = load("transforms", true, "sql", &mut problems);
    check_names(&models, "transforms", &mut problems);
    for m in &models {
        check_model(m, params, &mut problems);
    }
    check_cycles(&models, &mut problems);

    // metrics/ is read flat: a sub-folder would be silently skipped.
    let (dirs, files): (Vec<_>, Vec<_>) = read_sources(&root.join("metrics"), root, false, "sql")
        .into_iter()
        .partition(|(s, _)| root.join(&s.shown).is_dir());
    for (d, _) in dirs {
        problems.push(Problem {
            file: d.shown,
            line: 0,
            message: "metrics are read from the top of metrics/ only: this folder is ignored"
                .into(),
        });
    }
    let metric_sources: Vec<Source> = files.into_iter().map(|(s, _)| s).collect();
    check_names(&metric_sources, "metrics", &mut problems);
    // The categories and the translations: each problem of these files is reported, then checked against the rest.
    let translations = crate::texts::load_translations(&root.join("i18n")).unwrap_or_else(|e| {
        problems.push(Problem {
            file: "i18n".into(),
            line: 0,
            message: format!("{e:#}"),
        });
        Default::default()
    });
    let categories = crate::texts::load_categories(&root.join("metrics"), &translations)
        .unwrap_or_else(|e| {
            problems.push(Problem {
                file: format!("metrics/{}", crate::texts::CATEGORIES_FILE).into(),
                line: 0,
                message: format!("{e:#}"),
            });
            vec![]
        });
    let category_ids: Vec<&str> = categories.iter().map(|c| c.id.as_str()).collect();
    for m in &metric_sources {
        check_metric(m, params, &category_ids, &mut problems);
    }

    let rating_sources = load("ratings", false, "toml", &mut problems);
    check_names(&rating_sources, "ratings", &mut problems);
    // The ratings are checked against the metrics that parse; a broken metric is reported on its own.
    let parsed: Vec<metrics::Metric> = metric_sources
        .iter()
        .filter_map(|m| metrics::parse_metric(&m.name, &m.text).ok())
        .collect();
    if !parsed.is_empty() {
        for r in &rating_sources {
            check_rating(r, &parsed, &mut problems);
        }
    }

    let metric_names: Vec<&str> = metric_sources.iter().map(|m| m.name.as_str()).collect();
    let rating_names: Vec<&str> = rating_sources.iter().map(|r| r.name.as_str()).collect();
    for message in
        crate::texts::unknown_entries(&translations, &category_ids, &metric_names, &rating_names)
    {
        let (file, message) = message
            .split_once(": ")
            .map_or(("i18n", message.as_str()), |(f, m)| (f, m));
        problems.push(Problem {
            file: file.into(),
            line: 0,
            message: message.into(),
        });
    }

    report.models = models.len();
    report.metrics = metric_sources.len();
    report.ratings = rating_sources.len();
    problems.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    report.problems = problems;
    report
}

/// Refuses to go on when a file is wrong: the message lists every problem.
pub fn validate(root: &Path, params: Option<&BTreeMap<String, toml::Value>>) -> Result<Report> {
    let report = check_dir(root, params);
    if report.problems.is_empty() {
        return Ok(report);
    }
    let list: Vec<String> = report.problems.iter().map(|p| format!("  {p}")).collect();
    bail!(
        "{} problem{} in the SQL and TOML files:\n{}",
        list.len(),
        if list.len() == 1 { "" } else { "s" },
        list.join("\n")
    )
}

/// `pinkward check`
pub fn run(root: &Path, config: &Path) -> Result<()> {
    let started = std::time::Instant::now();
    let cfg = crate::config::Config::load(config);
    let params = match &cfg {
        Ok(c) => Some(&c.params),
        Err(e) => {
            println!("note: {e:#}; the names of the params are not checked");
            None
        }
    };
    let report = validate(root, params)?;
    println!(
        "ok: {} models, {} metrics, {} ratings in {:.0?}",
        report.models,
        report.metrics,
        report.ratings,
        started.elapsed()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config, db::Db, flatten::Batch, transform};
    use duckdb::Connection;

    fn root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("pinkward-check-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let categories = "[[category]]\nid = \"lane\"\nlabel = \"Lane\"\n[[category]]\nid = \"combat\"\nlabel = \"Combat\"\n";
        let defaults = [("metrics/categories.toml", categories)];
        let missing = defaults
            .iter()
            .filter(|(d, _)| files.iter().all(|(p, _)| p != d));
        for (path, text) in files.iter().chain(missing) {
            let p = dir.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        dir
    }

    /// Problems as `file:line: message`, for a project of a few files.
    fn problems(name: &str, files: &[(&str, &str)]) -> Vec<String> {
        let dir = project(name, files);
        let params: BTreeMap<String, toml::Value> =
            [("known".to_string(), toml::Value::Integer(1))].into();
        let report = check_dir(&dir, Some(&params));
        std::fs::remove_dir_all(&dir).ok();
        report.problems.iter().map(|p| p.to_string()).collect()
    }

    const METRIC: &str = "-- label: M\n-- direction: higher\n-- unit: gold\n-- category: lane\nSELECT player_id, match_key, role, 1.0 AS value FROM stg_participants\n";

    fn assert_one(found: Vec<String>, needle: &str) {
        assert_eq!(found.len(), 1, "{found:#?}");
        assert!(found[0].contains(needle), "{found:#?} lacks {needle:?}");
    }

    #[test]
    fn the_project_files_are_valid() {
        let cfg = config::Config::load(&root().join("pinkward.toml")).unwrap();
        let report = check_dir(&root(), Some(&cfg.params));
        let list: Vec<String> = report.problems.iter().map(|p| p.to_string()).collect();
        assert!(list.is_empty(), "{}", list.join("\n"));
        assert!(report.models > 20 && report.metrics > 50 && report.ratings >= 2);
    }

    #[test]
    fn a_valid_project_has_no_problem() {
        let found = problems(
            "ok",
            &[
                ("metrics/m.sql", METRIC),
                (
                    "transforms/a.sql",
                    "-- unique_key: match_key\nSELECT match_key FROM stg_participants",
                ),
                ("ratings/r.toml", "[weights]\nm = 1\n[weights.top]\nm = 2\n"),
            ],
        );
        assert!(found.is_empty(), "{found:#?}");
    }

    #[test]
    fn translations_live_in_i18n() {
        let fr = "[categories]\nlane = \"Lane\"\n[metrics.m]\nlabel = \"Mé\"\n[ratings.r]\ndescription = \"d\"\n";
        let rating = ("ratings/r.toml", "[weights]\nm = 1\n");
        assert!(problems(
            "lang",
            &[("metrics/m.sql", METRIC), ("i18n/fr.toml", fr), rating]
        )
        .is_empty());
        let found = problems(
            "lang2",
            &[(
                "metrics/m.sql",
                &METRIC.replace("-- label: M", "-- label: M\n-- label.fr: Mé"),
            )],
        );
        assert_one(
            found,
            "metrics/m.sql:2: `label.fr`: translations go in i18n/<lang>.toml",
        );
        let found = problems(
            "lang3",
            &[
                ("metrics/m.sql", METRIC),
                ("i18n/fr.toml", "[metrics.n]\nlabel = \"x\"\n"),
            ],
        );
        assert_one(found, "i18n/fr.toml: unknown metric \"n\"");
        let found = problems(
            "lang4",
            &[
                ("metrics/m.sql", METRIC),
                ("i18n/fr.toml", "[metrics.m]\nlabell = \"x\"\n"),
            ],
        );
        assert_one(found, "unknown field `labell`");
    }

    #[test]
    fn categories_come_from_their_file() {
        let draft = "[[category]]\nid = \"draft\"\nlabel = \"Draft\"\n";
        let metric = METRIC.replace("lane", "draft");
        assert!(problems(
            "cat",
            &[
                ("metrics/m.sql", &metric),
                ("metrics/categories.toml", draft)
            ]
        )
        .is_empty());
        let found = problems(
            "cat2",
            &[("metrics/m.sql", &METRIC.replace("-- category: lane\n", ""))],
        );
        assert_one(found, "`category` is required (one of lane, combat)");
    }

    #[test]
    fn metric_headers_are_checked_with_their_line() {
        let found = problems(
            "h1",
            &[("metrics/m.sql", &METRIC.replace("direction", "directon"))],
        );
        assert_one(found, "metrics/m.sql:2: unknown header `directon`");
        let found = problems("h2", &[("metrics/m.sql", &METRIC.replace("higher", "up"))]);
        assert_one(
            found,
            "metrics/m.sql:2: `direction: up` must be one of higher, lower, none",
        );
        let found = problems(
            "h3",
            &[("metrics/m.sql", &METRIC.replace("lane", "laning"))],
        );
        assert_one(found, "metrics/m.sql:4: `category: laning` must be one of");
        // A unit is a label: any text (the interface writes a unit it does not know as it is).
        assert!(problems("h4", &[("metrics/m.sql", &METRIC.replace("gold", "wards"))]).is_empty());
        let found = problems(
            "h5",
            &[(
                "metrics/m.sql",
                &METRIC.replace("-- direction: higher", "-- featured: yes"),
            )],
        );
        assert_one(found, "metrics/m.sql:2: `featured: yes`");
        let found = problems(
            "h6",
            &[(
                "metrics/m.sql",
                &METRIC.replace("-- unit: gold", "-- label: again"),
            )],
        );
        assert_one(
            found,
            "metrics/m.sql:3: header `label` is already set on line 1",
        );
    }

    #[test]
    fn prose_comments_are_not_headers() {
        let sql = METRIC.replace(
            "-- label: M",
            "-- Gold lead at 15: the team's, not the player's.\n-- label: M",
        );
        assert!(problems("prose", &[("metrics/m.sql", &sql)]).is_empty());
        let sql = METRIC.replace(
            "-- label: M",
            "-- Note: single word before the colon is read as a header\n-- label: M",
        );
        assert_one(
            problems("prose2", &[("metrics/m.sql", &sql)]),
            "unknown header `note`",
        );
    }

    #[test]
    fn a_metric_must_return_its_columns() {
        let found = problems(
            "cols",
            &[(
                "metrics/m.sql",
                "-- label: M\n-- category: lane\nSELECT player_id, role, 1 AS val FROM stg_participants",
            )],
        );
        assert_one(
            found,
            "metrics/m.sql:3: the query never mentions value, match_key",
        );
        let player = "-- grain: player\n-- category: lane\nSELECT player_id, role, 1 AS value FROM prof_games";
        assert_one(
            problems("cols2", &[("metrics/m.sql", player)]),
            "never mentions games",
        );
    }

    #[test]
    fn model_headers_are_checked() {
        let m = |sql: &str| problems("model", &[("transforms/a.sql", sql)]);
        assert_one(
            m("-- unique_key: nope\nSELECT match_key FROM stg_participants"),
            "transforms/a.sql:1: `unique_key: nope` is not in the query",
        );
        assert_one(
            m("-- materialized: views\nSELECT 1"),
            "transforms/a.sql:1: `materialized: views` must be table or view",
        );
        assert_one(m("-- threads: 0\nSELECT 1"), "`threads: 0`");
        assert_one(m("-- unique_key: match_key\n-- materialized: view\nSELECT match_key FROM stg_participants"), "a view cannot be incremental");
        assert_one(
            m("-- target: win\nSELECT 1 AS win"),
            "`target` only applies with `-- fit: logistic`",
        );
        assert_one(m("-- fit: logistic\nSELECT 1 AS win"), "needs a -- target");
        assert_one(
            m("-- fit: logistic\n-- target: loss\nSELECT 1 AS win"),
            "`target: loss` is not in the query",
        );
        assert_one(
            m("-- fit: ridge\n-- target: win\nSELECT 1 AS win"),
            "not supported",
        );
        assert_one(
            m("SELECT * FROM riot_nothing"),
            "unknown flat table `riot_nothing`",
        );
        assert_one(
            m("SELECT getvariable('unknown_param')"),
            "transforms/a.sql:1: `getvariable('unknown_param')`",
        );
        assert!(
            m("SELECT getvariable('known'), getvariable('pw_now'), riot_id FROM riot_matches")
                .is_empty()
        );
        assert_one(
            problems("model2", &[("transforms/riot_x.sql", "SELECT 1")]),
            "a table the engine writes itself",
        );
        assert_one(
            problems("model3", &[("transforms/metric_values.sql", "SELECT 1")]),
            "a table the engine writes itself",
        );
    }

    #[test]
    fn duplicates_and_cycles_are_found() {
        let found = problems(
            "dup",
            &[
                ("transforms/a/x.sql", "SELECT 1"),
                ("transforms/b/X.sql", "SELECT 2"),
            ],
        );
        assert_one(found, "two transforms are named");
        let found = problems(
            "cycle",
            &[
                ("transforms/a.sql", "SELECT *\nFROM b"),
                ("transforms/b.sql", "SELECT * FROM c"),
                ("transforms/c.sql", "SELECT * FROM a"),
            ],
        );
        assert_one(
            found,
            "transforms/a.sql:2: dependency cycle: a -> b -> c -> a",
        );
    }

    #[test]
    fn a_metrics_subfolder_is_reported() {
        let found = problems("sub", &[("metrics/old/m.sql", METRIC)]);
        assert_one(
            found,
            "metrics/old: metrics are read from the top of metrics/ only",
        );
    }

    #[test]
    fn ratings_are_checked() {
        let files = |rating: &str| {
            vec![
                ("metrics/m.sql", METRIC.to_string()),
                ("metrics/n.sql", METRIC.replace("higher", "none")),
                ("ratings/r.toml", rating.to_string()),
            ]
        };
        let run = |name: &str, rating: &str| {
            let f = files(rating);
            let refs: Vec<(&str, &str)> = f.iter().map(|(a, b)| (*a, b.as_str())).collect();
            problems(name, &refs)
        };
        assert_one(
            run("r1", "label = \"R\"\n\n[weights]\nm = 1\nzzz = 2\n"),
            "ratings/r.toml:5: unknown metric `zzz`",
        );
        assert_one(
            run("r2", "[weights]\nm = 1\n\n[weights.JUNGLE]\nzzz = 2\n"),
            "ratings/r.toml:5: unknown metric `zzz`",
        );
        assert_one(
            run("r3", "[weights]\nm = 1\nn = 1\n"),
            "ratings/r.toml:3: metric `n` has `direction: none`",
        );
        assert_one(
            run("r4", "[weights]\nm = 1\n[weights.MID]\nm = 2\n"),
            "ratings/r.toml:3: unknown role `MID`",
        );
        assert_one(run("r5", "[weights]\nm = -1\n"), "0 or more");
        assert_one(run("r6", "[weights]\nm = 0\n"), "every weight is 0");
        assert_one(
            run("r7", "[weights\nm = 1\n"),
            "ratings/r.toml:1: not valid TOML",
        );
    }

    // Tests per metric: `tests/metrics.toml` lists, per metric, the average value the pipeline gives a player of
    // the fixtures (the fake games of `tests/fixtures`, built by `generate.py`). Add a `[[expect]]` for your metric.

    #[derive(serde::Deserialize)]
    struct Expectations {
        expect: Vec<Expect>,
    }

    #[derive(serde::Deserialize)]
    struct Expect {
        metric: String,
        player: String,
        role: Option<String>,
        avg: f64,
        why: Option<String>,
    }

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(root().join("tests/fixtures").join(name)).unwrap()
    }

    #[test]
    fn metrics_give_the_expected_values_on_the_fixtures() {
        let tmp = std::env::temp_dir().join(format!("pinkward-expect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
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

        let mut cfg = config::Config::load(&root().join("pinkward.toml")).unwrap();
        cfg.storage.dir = tmp.clone();
        cfg.storage.arrival = false;
        cfg.params
            .insert("percentile_min_games".to_string(), toml::Value::Integer(1));
        let db = Db(std::sync::Arc::new(std::sync::Mutex::new(
            Connection::open_in_memory().unwrap(),
        )));
        transform::run_once(
            &cfg,
            &db,
            &root().join("transforms"),
            &root().join("metrics"),
        )
        .unwrap();

        let text = std::fs::read_to_string(root().join("tests/metrics.toml")).unwrap();
        let expectations: Expectations = toml::from_str(&text).unwrap();
        assert!(expectations.expect.len() >= 5);
        let mut wrong = vec![];
        for e in &expectations.expect {
            let role = e
                .role
                .as_deref()
                .map_or(String::new(), |r| format!("AND role = '{r}'"));
            let got: Option<f64> = db
                .with(|c| {
                    Ok(c.query_row(
                        &format!(
                            "SELECT avg(avg_value) FROM metric_player WHERE metric = '{}' AND player_id = pw_player_id('{}') {role}",
                            e.metric, e.player
                        ),
                        [],
                        |r| r.get(0),
                    )?)
                })
                .unwrap();
            if !got.is_some_and(|g| (g - e.avg).abs() < 1e-9) {
                wrong.push(format!(
                    "{} for {}: expected {}, got {got:?}{}",
                    e.metric,
                    e.player,
                    e.avg,
                    e.why.as_ref().map_or(String::new(), |w| format!(" ({w})"))
                ));
            }
        }
        std::fs::remove_dir_all(&tmp).ok();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
