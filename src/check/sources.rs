//! Source files read for the check, the problem collector and duplicate names.

use super::Problem;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub(super) struct Source {
    /// Path as shown in messages (relative to the root)
    pub(super) shown: PathBuf,
    pub(super) name: String,
    pub(super) text: String,
}

pub(super) struct Out<'a> {
    pub(super) file: &'a Path,
    pub(super) problems: &'a mut Vec<Problem>,
}

impl Out<'_> {
    pub(super) fn at(&mut self, line: usize, message: impl Into<String>) {
        self.problems.push(Problem {
            file: self.file.to_path_buf(),
            line,
            message: message.into(),
        });
    }
}

pub(super) fn read_sources(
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

pub(super) fn check_names(sources: &[Source], kind: &str, problems: &mut Vec<Problem>) {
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
