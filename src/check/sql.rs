//! SQL text helpers and checks of table and parameter references.

use super::sources::Out;
use crate::{flatten::DEFS, transform::strip_sql};
use std::collections::{BTreeMap, BTreeSet};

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

pub(super) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `SELECT *`, `SELECT t.*`, `SELECT a, *`: column names cannot be checked against the text.
pub(super) fn has_wildcard(sql: &str) -> bool {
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
pub(super) fn line_of_word(sql: &str, word: &str) -> usize {
    sql.lines()
        .position(|l| has_word(code_of(l), &word.to_lowercase()))
        .map_or(0, |i| i + 1)
}

/// First line of the code (the end of the header block).
pub(super) fn body_line(sql: &str) -> usize {
    sql.lines()
        .position(|l| !l.trim().is_empty() && !l.trim().starts_with("--"))
        .map_or(1, |i| i + 1)
}

pub(super) fn words(sql: &str) -> BTreeSet<String> {
    strip_sql(sql, true)
        .split(|c: char| !is_word_char(c))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// `riot_*` tables read by a `FROM` or a `JOIN` that do not exist, and `getvariable('x')` with no `x` in
/// `[params]`.
pub(super) fn check_references(
    sql: &str,
    params: Option<&BTreeMap<String, toml::Value>>,
    out: &mut Out,
) {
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
