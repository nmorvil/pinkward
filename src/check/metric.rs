//! Checks of metric SQL files: headers, returned columns and references.

use super::{
    headers::{check_keys, get, headers},
    sources::{Out, Source},
    sql::{body_line, check_references, has_wildcard, words},
    Problem,
};
use crate::{metrics, transform::strip_sql};
use std::collections::BTreeMap;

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

pub(super) fn check_metric(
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
