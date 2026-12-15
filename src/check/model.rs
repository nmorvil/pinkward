//! Checks of transform model SQL files, their names and dependency cycles.

use super::{
    headers::{check_keys, get, headers},
    sources::{Out, Source},
    sql::{check_references, has_wildcard, is_word_char, line_of_word, words},
    Problem,
};
use crate::transform::{references, strip_sql};
use std::collections::BTreeMap;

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

pub(super) fn check_model(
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
pub(super) fn check_cycles(models: &[Source], problems: &mut Vec<Problem>) {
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
