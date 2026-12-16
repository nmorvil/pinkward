//! `-- keeps: <column> in <param>`: a model that keeps only some values of a column (the minutes of `lane_minute`,
//! listed in `[params] lane_minutes`). A metric or a model that asks for another value would read nothing, silently:
//! it is refused here, with the value to add.

use super::{
    headers::{get, headers},
    sources::Source,
    Problem,
};
use crate::transform::{references, strip_sql};
use std::collections::{BTreeMap, BTreeSet};

struct Kept {
    model: String,
    column: String,
    param: String,
    /// What the model and the views reading it are called: a reader of any of them reads the kept values.
    names: BTreeSet<String>,
}

/// The `keeps` header of `s`, if it has a well-formed one; a malformed one is a problem of `s`.
fn kept(s: &Source, problems: &mut Vec<Problem>) -> Option<Kept> {
    let hs = headers(&s.text);
    let h = get(&hs, "keeps")?;
    let parts: Vec<&str> = h.value.split_whitespace().collect();
    match parts.as_slice() {
        [column, "in", param] => Some(Kept {
            model: s.name.to_lowercase(),
            column: column.to_lowercase(),
            param: param.to_string(),
            names: BTreeSet::from([s.name.to_lowercase()]),
        }),
        _ => {
            problems.push(Problem {
                file: s.shown.clone(),
                line: h.line,
                message: format!(
                    "`keeps: {}` must read `keeps: <column> in <param>`",
                    h.value
                ),
            });
            None
        }
    }
}

/// The whole numbers of a `[params]` list.
fn values(v: &toml::Value) -> Option<Vec<i64>> {
    v.as_array()?.iter().map(toml::Value::as_integer).collect()
}

/// Each `<column> = n` and `<column> IN (n, m)` of the SQL (comments and strings left out), with its line.
fn asked(sql: &str, column: &str) -> Vec<(i64, usize)> {
    let code = strip_sql(sql, true);
    let mut tokens: Vec<(String, usize)> = vec![];
    for (i, line) in code.lines().enumerate() {
        let mut word = String::new();
        for c in line.chars().chain(std::iter::once(' ')) {
            if c.is_alphanumeric() || c == '_' {
                word.push(c);
            } else {
                if !word.is_empty() {
                    tokens.push((std::mem::take(&mut word).to_lowercase(), i + 1));
                }
                if !c.is_whitespace() {
                    tokens.push((c.to_string(), i + 1));
                }
            }
        }
    }
    let number = |t: Option<&(String, usize)>| t.and_then(|(w, _)| w.parse::<i64>().ok());
    let mut out = vec![];
    for (i, (t, line)) in tokens.iter().enumerate() {
        if t != column {
            continue;
        }
        let next = |k: usize| tokens.get(i + k).map(|(w, _)| w.as_str());
        if next(1) == Some("=") {
            if let Some(n) = number(tokens.get(i + 2)) {
                out.push((n, *line));
            }
        } else if next(1) == Some("in") && next(2) == Some("(") {
            let mut k = i + 3;
            while let Some(n) = number(tokens.get(k)) {
                out.push((n, *line));
                match tokens.get(k + 1).map(|(w, _)| w.as_str()) {
                    Some(",") => k += 2,
                    _ => break,
                }
            }
        }
    }
    out
}

/// Every model with a `keeps` header: its param exists and lists whole numbers, and no metric or model asks for a
/// value it does not keep.
pub(super) fn check_kept(
    models: &[Source],
    metrics: &[Source],
    params: Option<&BTreeMap<String, toml::Value>>,
    problems: &mut Vec<Problem>,
) {
    let views: Vec<(String, BTreeSet<String>)> = models
        .iter()
        .filter(|m| {
            get(&headers(&m.text), "materialized")
                .is_some_and(|h| h.value.eq_ignore_ascii_case("view"))
        })
        .map(|m| (m.name.to_lowercase(), references(&m.text)))
        .collect();
    for m in models {
        let Some(mut k) = kept(m, problems) else {
            continue;
        };
        let Some(params) = params else {
            continue;
        };
        let line = get(&headers(&m.text), "keeps").map_or(0, |h| h.line);
        let Some(list) = params.get(&k.param).and_then(values) else {
            problems.push(Problem {
                file: m.shown.clone(),
                line,
                message: format!(
                    "`keeps: {} in {}`: [params] of pinkward.toml needs `{} = [...]`, a list of whole numbers",
                    k.column, k.param, k.param
                ),
            });
            continue;
        };
        // The views that read the model (or a view of it) show the same values.
        loop {
            let more: Vec<String> = views
                .iter()
                .filter(|(v, reads)| {
                    !k.names.contains(v) && reads.iter().any(|r| k.names.contains(r))
                })
                .map(|(v, _)| v.clone())
                .collect();
            if more.is_empty() {
                break;
            }
            k.names.extend(more);
        }
        for reader in models.iter().chain(metrics) {
            if reader.name.eq_ignore_ascii_case(&k.model)
                || !references(&reader.text).iter().any(|r| k.names.contains(r))
            {
                continue;
            }
            for (n, line) in asked(&reader.text, &k.column) {
                if !list.contains(&n) {
                    problems.push(Problem {
                        file: reader.shown.clone(),
                        line,
                        message: format!(
                            "reads {} {n} of `{}`, which keeps only {} {list:?} (`{}` in [params] of pinkward.toml): add {n} there",
                            k.column, k.model, k.column, k.param
                        ),
                    });
                }
            }
        }
    }
}
