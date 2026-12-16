//! Parsing and checking `-- key: value` headers of SQL files.

use super::sources::Out;
use std::collections::BTreeMap;

pub(super) struct Header {
    pub(super) line: usize,
    pub(super) key: String,
    pub(super) value: String,
}

/// The leading `-- key: value` lines (what `metrics::parse_header` reads). A comment whose text before the first
/// colon is not a single lowercase word (`-- Gold lead of each team: ...`) is prose, not a header.
pub(super) fn headers(sql: &str) -> Vec<Header> {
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

pub(super) fn check_keys(hs: &[Header], known: &[&str], out: &mut Out) {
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

pub(super) fn get<'a>(hs: &'a [Header], key: &str) -> Option<&'a Header> {
    hs.iter().find(|h| h.key == key)
}
