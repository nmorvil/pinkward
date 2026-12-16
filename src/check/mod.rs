//! `pinkward check`: reads every `transforms/**/*.sql`, `metrics/*.sql` and `ratings/*.toml` and refuses what the
//! engine would refuse late, or worse, accept silently (a mistyped header is ignored by the header parser), with
//! the file and the line. It computes nothing and opens no database: it takes milliseconds, and `transform` runs it
//! at the start of every pass.
//!
//! - `sources.rs`: source files read for the check, the problem collector and duplicate names.
//! - `headers.rs`: parsing and checking `-- key: value` headers of SQL files.
//! - `sql.rs`: SQL text helpers and checks of table and parameter references.
//! - `metric.rs`: checks of metric SQL files.
//! - `model.rs`: checks of transform model SQL files and their dependency cycles.
//! - `rating.rs`: checks of rating TOML files.
//! - `tests.rs`: tests spanning the module.

mod headers;
mod keeps;
mod metric;
mod model;
mod rating;
mod sources;
mod sql;

#[cfg(test)]
mod tests;

use crate::metrics;
use anyhow::{bail, Result};
use metric::check_metric;
use model::{check_cycles, check_model};
use rating::check_rating;
use sources::{check_names, read_sources, Entry};
use std::{
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
};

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

/// Checks the project at `root` (the folder with `transforms/`, `metrics/`, `ratings/`). `params` are the
/// `[params]` of `pinkward.toml`: `None` skips the check of `getvariable()` names.
pub fn check_dir(root: &Path, params: Option<&BTreeMap<String, toml::Value>>) -> Report {
    let mut report = Report::default();
    let mut problems = vec![];
    let load = |dir: &str, recursive: bool, ext: &str, problems: &mut Vec<Problem>| {
        read_sources(&root.join(dir), root, recursive, ext)
            .into_iter()
            .filter_map(|entry| match entry {
                Entry::File(s, Some(e)) => {
                    problems.push(Problem {
                        file: s.shown,
                        line: 0,
                        message: format!("cannot be read: {e}"),
                    });
                    None
                }
                Entry::File(s, None) => Some(s),
                Entry::Dir(p) => {
                    problems.push(Problem {
                        file: p,
                        line: 0,
                        message: "cannot be read: Is a directory".into(),
                    });
                    None
                }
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
    let mut metric_sources = vec![];
    for entry in read_sources(&root.join("metrics"), root, false, "sql") {
        match entry {
            Entry::File(s, Some(e)) => problems.push(Problem {
                file: s.shown,
                line: 0,
                message: format!("cannot be read: {e}"),
            }),
            Entry::File(s, None) => metric_sources.push(s),
            Entry::Dir(p) => problems.push(Problem {
                file: p,
                line: 0,
                message: "metrics are read from the top of metrics/ only: this folder is ignored"
                    .into(),
            }),
        }
    }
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
    keeps::check_kept(&models, &metric_sources, params, &mut problems);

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
