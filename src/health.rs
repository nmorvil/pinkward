//! What `GET /api/health` reports: the last collection and transform passes of this process, their errors, the
//! free disk space of the data directory, and whether the collection is paused for it.
//!
//! One state per process (a process has one data directory): `run` fills both halves, `collect --watch` the
//! collection's, `serve` alone none. The last successful transform pass is also read from `_run_stats` at
//! startup, so a restart does not forget it.

use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::Instant,
};

#[derive(Default, Clone)]
pub struct Pass {
    /// End of the last pass that succeeded.
    pub last_ok_at: Option<DateTime<Utc>>,
    /// Its duration, seconds.
    pub last_ok_secs: Option<f64>,
    /// Start of the pass in progress, if any.
    pub running_since: Option<DateTime<Utc>>,
    /// Last failure (kept until a pass succeeds).
    pub last_error: Option<String>,
    pub last_error_at: Option<DateTime<Utc>>,
}

fn at(t: &Option<DateTime<Utc>>) -> Value {
    t.map_or(Value::Null, |t| {
        Value::String(t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
    })
}

impl Pass {
    fn json(&self) -> Value {
        json!({
            "last_ok_at": at(&self.last_ok_at),
            "last_ok_secs": self.last_ok_secs.map(|s| s.round()),
            "running_since": at(&self.running_since),
            "last_error": self.last_error,
            "last_error_at": at(&self.last_error_at),
        })
    }
}

#[derive(Default)]
struct State {
    dir: PathBuf,
    min_free_gb: f64,
    collect: Pass,
    /// New matches of the last successful collection pass.
    collect_matches: Option<u64>,
    transform: Pass,
    /// End of the last pass that ranked the players again (references, percentiles, ratings).
    ranked_at: Option<DateTime<Utc>>,
    /// Riot answered 401 or 403: the key is invalid or expired. Cleared by a pass that succeeds.
    key_refused: bool,
    /// The collection is paused: less than `min_free_gb` free.
    paused_for_disk: bool,
    started: Option<DateTime<Utc>>,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Default::default)
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(&mut state().lock().expect("health poisoned"))
}

/// Called once by `main`: the directory of the raw lots, whose disk is watched (it may be mounted apart), and the last pass and ranking recorded in the
/// database.
pub fn init(
    dir: &Path,
    min_free_gb: f64,
    last_transform: Option<DateTime<Utc>>,
    last_ranking: Option<DateTime<Utc>>,
) {
    with(|s| {
        s.dir = dir.to_path_buf();
        s.min_free_gb = min_free_gb;
        s.started = Some(Utc::now());
        s.transform.last_ok_at = last_transform;
        s.ranked_at = last_ranking;
    })
}

/// The last ranking, as recorded in the database after a transform pass.
pub fn ranked(at: Option<DateTime<Utc>>) {
    with(|s| s.ranked_at = at)
}

/// Free space on the file system of `dir`, in bytes.
pub fn free_bytes(dir: &Path) -> std::io::Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes())?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` is a valid C string and `st` a writable statvfs.
    if unsafe { libc::statvfs(path.as_ptr(), &mut st) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(st.f_bavail as u64 * st.f_frsize as u64)
}

pub fn gb(bytes: u64) -> f64 {
    bytes as f64 / 1e9
}

/// A pass of `collect` or `transform`, timed from `start` to `ok` or `failed`.
pub enum Kind {
    Collect,
    Transform,
}

pub struct Running {
    kind: Kind,
    started: Instant,
}

fn pass<'a>(s: &'a mut State, kind: &Kind) -> &'a mut Pass {
    match kind {
        Kind::Collect => &mut s.collect,
        Kind::Transform => &mut s.transform,
    }
}

pub fn start(kind: Kind) -> Running {
    with(|s| pass(s, &kind).running_since = Some(Utc::now()));
    Running {
        kind,
        started: Instant::now(),
    }
}

impl Running {
    pub fn ok(self) {
        let secs = self.started.elapsed().as_secs_f64();
        with(|s| {
            if matches!(self.kind, Kind::Collect) {
                s.key_refused = false;
            }
            let p = pass(s, &self.kind);
            p.running_since = None;
            p.last_ok_at = Some(Utc::now());
            p.last_ok_secs = Some(secs);
            p.last_error = None;
            p.last_error_at = None;
        })
    }

    pub fn failed(self, e: &anyhow::Error) {
        let refused = e
            .chain()
            .any(|c| c.downcast_ref::<crate::riot::KeyRefused>().is_some());
        with(|s| {
            if refused {
                s.key_refused = true;
            }
            let p = pass(s, &self.kind);
            p.running_since = None;
            p.last_error = Some(format!("{e:#}"));
            p.last_error_at = Some(Utc::now());
        })
    }
}

pub fn collected(matches: u64) {
    with(|s| s.collect_matches = Some(matches))
}

/// Whether the collection may run: false, and the pause recorded, under `min_free_gb` free. With no threshold or
/// when the space cannot be read, it runs.
pub fn disk_allows_collection() -> bool {
    let (dir, min) = with(|s| (s.dir.clone(), s.min_free_gb));
    let allowed = min <= 0.0 || free_bytes(&dir).map_or(true, |b| gb(b) >= min);
    with(|s| s.paused_for_disk = !allowed);
    allowed
}

/// The body of `GET /api/health`.
pub fn report() -> Value {
    with(|s| {
        let free = free_bytes(&s.dir).ok().map(gb);
        let mut problems: Vec<&str> = vec![];
        if s.key_refused {
            problems.push("riot_key_refused");
        }
        if s.paused_for_disk {
            problems.push("collection_paused_low_disk");
        }
        if s.collect.last_error.is_some() {
            problems.push("last_collection_failed");
        }
        if s.transform.last_error.is_some() {
            problems.push("last_transform_failed");
        }
        let mut transform = s.transform.json();
        transform["last_ranked_at"] = at(&s.ranked_at);
        let mut collect = s.collect.json();
        collect["last_new_matches"] = json!(s.collect_matches);
        collect["key_refused"] = json!(s.key_refused);
        collect["paused_for_disk"] = json!(s.paused_for_disk);
        json!({
            "ok": problems.is_empty(),
            "problems": problems,
            "version": env!("CARGO_PKG_VERSION"),
            "started_at": at(&s.started),
            "collect": collect,
            "transform": transform,
            "disk": {
                "free_gb": free.map(|g| (g * 10.0).round() / 10.0),
                "min_free_gb": s.min_free_gb,
            },
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_space_of_a_directory() {
        assert!(free_bytes(Path::new(".")).unwrap() > 0);
        assert!(free_bytes(Path::new("/no/such/dir")).is_err());
    }

    // The only test touching the process-wide state.
    #[test]
    fn a_refused_key_and_a_low_disk_are_reported_until_a_pass_succeeds() {
        init(Path::new("."), 1e9, None, None);
        assert!(!disk_allows_collection());
        let e = anyhow::Error::new(crate::riot::KeyRefused("401 on match-v5".into()))
            .context("listing");
        start(Kind::Collect).failed(&e);
        start(Kind::Transform).ok();
        let r = report();
        assert_eq!(r["ok"], false);
        assert_eq!(r["collect"]["key_refused"], true);
        assert_eq!(r["collect"]["paused_for_disk"], true);
        assert!(r["collect"]["last_error"]
            .as_str()
            .unwrap()
            .contains("refused the key"));
        assert!(r["transform"]["last_ok_at"].is_string());
        assert!(r["transform"]["last_ranked_at"].is_null());
        assert!(r["disk"]["free_gb"].as_f64().unwrap() > 0.0);

        init(Path::new("."), 0.0, None, None);
        assert!(disk_allows_collection());
        start(Kind::Collect).ok();
        let r = report();
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["problems"], json!([]));
    }
}
