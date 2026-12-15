//! Checks of rating TOML files: weights, roles and known metrics.

use super::{
    sources::{Out, Source},
    Problem,
};
use crate::{metrics, ratings};

const ROLES: [&str; 5] = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY"];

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

pub(super) fn check_rating(s: &Source, metrics: &[metrics::Metric], problems: &mut Vec<Problem>) {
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
