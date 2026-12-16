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

pub(super) enum Entry {
    /// A source file and how reading it failed, if it did.
    File(Source, Option<String>),
    /// A directory found while reading a non-recursive folder.
    Dir(PathBuf),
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

pub(super) fn read_sources(dir: &Path, root: &Path, recursive: bool, ext: &str) -> Vec<Entry> {
    // (path, read_dir error; a directory found by a non-recursive scan has no error)
    fn walk(dir: &Path, recursive: bool, ext: &str, out: &mut Vec<(PathBuf, Option<String>)>) {
        let rd = match std::fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                out.push((dir.to_path_buf(), Some(e.to_string())));
                return;
            }
        };
        for entry in rd {
            let p = match entry {
                Ok(e) => e.path(),
                Err(e) => {
                    out.push((dir.to_path_buf(), Some(e.to_string())));
                    continue;
                }
            };
            if p.is_dir() {
                if recursive {
                    walk(&p, recursive, ext, out);
                } else {
                    out.push((p, None));
                }
            } else if p.extension().is_some_and(|x| x == ext) {
                out.push((p, None));
            }
        }
    }
    let mut entries = vec![];
    walk(dir, recursive, ext, &mut entries);
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
        .into_iter()
        .map(|(p, err)| {
            let shown = p.strip_prefix(root).unwrap_or(&p).to_path_buf();
            if let Some(e) = err {
                let name = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_string();
                return Entry::File(
                    Source {
                        shown,
                        name,
                        text: String::new(),
                    },
                    Some(e),
                );
            }
            if p.is_dir() {
                return Entry::Dir(shown);
            }
            let name = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            match std::fs::read_to_string(&p) {
                Ok(text) => Entry::File(Source { shown, name, text }, None),
                Err(e) => Entry::File(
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
