// Riot API client and rate limiter
use crate::config::Config;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};

/// The Riot API key: the content of the file named by `RIOT_API_KEY_FILE` when it has one, else `RIOT_API_KEY`. It
/// is read again at every collection pass, so a key written to that file replaces the previous one without a restart
/// (the hosted instance uses a personal key, which does not expire but can be refused or revoked).
pub fn read_key() -> Option<String> {
    std::env::var_os("RIOT_API_KEY_FILE")
        .and_then(|path| std::fs::read_to_string(path).ok())
        .filter(|k| !k.trim().is_empty())
        .or_else(|| std::env::var("RIOT_API_KEY").ok())
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
}

#[derive(Clone, Copy, PartialEq)]
enum KeyState {
    Missing,
    Valid,
    Refused,
}

/// What this process last learnt of the key, and since when (for `/api/health`).
static KEY_STATE: Mutex<Option<(KeyState, chrono::DateTime<chrono::Utc>)>> = Mutex::new(None);

fn set_key_state(state: KeyState) {
    let mut s = KEY_STATE.lock().expect("key state poisoned");
    if s.map(|(k, _)| k) != Some(state) {
        *s = Some((state, chrono::Utc::now()));
    }
}

/// `{"state": "missing" | "valid" | "refused", "since": ...}`, or null when this process has not collected yet.
pub fn key_health() -> Value {
    match *KEY_STATE.lock().expect("key state poisoned") {
        None => Value::Null,
        Some((state, since)) => serde_json::json!({
            "state": match state {
                KeyState::Missing => "missing",
                KeyState::Valid => "valid",
                KeyState::Refused => "refused",
            },
            "since": since.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        }),
    }
}

/// Parses `100:120,20:1` into `[(100, 120), (20, 1)]` (count, seconds).
pub fn parse_pairs(s: &str) -> Vec<(u32, u64)> {
    s.split(',')
        .filter_map(|part| {
            let (a, b) = part.trim().split_once(':')?;
            Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
        })
        .collect()
}

struct Window {
    max: u32,
    secs: u64,
    hits: VecDeque<Instant>,
}

impl Window {
    fn new(max: u32, secs: u64) -> Self {
        Window {
            max,
            secs,
            hits: VecDeque::new(),
        }
    }

    fn prune(&mut self, now: Instant) {
        let span = Duration::from_secs(self.secs);
        while let Some(&t) = self.hits.front() {
            if now.duration_since(t) >= span {
                self.hits.pop_front();
            } else {
                break;
            }
        }
    }

    fn cap(&self, share: f64) -> usize {
        ((self.max as f64 * share).floor() as usize).max(1)
    }

    fn wait(&self, share: f64, now: Instant) -> Duration {
        let cap = self.cap(share);
        if self.hits.len() < cap {
            return Duration::ZERO;
        }
        let oldest_blocking = self.hits[self.hits.len() - cap];
        (oldest_blocking + Duration::from_secs(self.secs)).saturating_duration_since(now)
    }
}

/// Sliding-window limiter, one bucket per (routing host, scope), where scope is `app` or a method name.
pub struct Limiter {
    share: f64,
    buckets: Mutex<HashMap<String, Vec<Window>>>,
    blocked: Mutex<HashMap<String, Instant>>,
}

impl Limiter {
    pub fn new(share: f64) -> Self {
        Limiter {
            share: share.clamp(0.01, 1.0),
            buckets: Mutex::new(HashMap::new()),
            blocked: Mutex::new(HashMap::new()),
        }
    }

    /// Before the first response we know nothing: stay at 1 req/s.
    fn fresh() -> Vec<Window> {
        vec![Window::new(1, 1)]
    }

    /// Reserves a slot in every bucket, or returns how long to wait before trying again.
    pub fn reserve(&self, keys: &[&str], now: Instant) -> Duration {
        let mut wait = Duration::ZERO;
        {
            let blocked = self.blocked.lock().expect("limiter poisoned");
            for k in keys {
                if let Some(until) = blocked.get(*k) {
                    wait = wait.max(until.saturating_duration_since(now));
                }
            }
        }
        if !wait.is_zero() {
            return wait;
        }
        let mut map = self.buckets.lock().expect("limiter poisoned");
        for k in keys {
            let ws = map.entry((*k).to_string()).or_insert_with(Self::fresh);
            for w in ws.iter_mut() {
                w.prune(now);
                wait = wait.max(w.wait(self.share, now));
            }
        }
        if wait.is_zero() {
            for k in keys {
                for w in map.get_mut(*k).into_iter().flatten() {
                    w.hits.push_back(now);
                }
            }
        }
        wait
    }

    /// After a 429, holds every request on this bucket until `until`.
    pub fn block(&self, key: &str, until: Instant) {
        let mut blocked = self.blocked.lock().expect("limiter poisoned");
        let e = blocked.entry(key.to_string()).or_insert(until);
        *e = (*e).max(until);
    }

    /// Adopts the limits and counts reported by Riot for one bucket.
    pub fn update(&self, key: &str, limits: Option<&str>, counts: Option<&str>, now: Instant) {
        let mut map = self.buckets.lock().expect("limiter poisoned");
        let ws = map.entry(key.to_string()).or_insert_with(Self::fresh);
        if let Some(l) = limits {
            let parsed = parse_pairs(l);
            if !parsed.is_empty() {
                let mut old: HashMap<u64, VecDeque<Instant>> =
                    ws.drain(..).map(|w| (w.secs, w.hits)).collect();
                *ws = parsed
                    .into_iter()
                    .map(|(max, secs)| {
                        let mut w = Window::new(max, secs);
                        w.hits = old.remove(&secs).unwrap_or_default();
                        w
                    })
                    .collect();
            }
        }
        if let Some(c) = counts {
            for (count, secs) in parse_pairs(c) {
                if let Some(w) = ws.iter_mut().find(|w| w.secs == secs) {
                    w.prune(now);
                    while (w.hits.len() as u32) < count {
                        w.hits.push_back(now);
                    }
                }
            }
        }
    }

    /// Human-readable usage of one bucket, for logs.
    pub fn usage(&self, key: &str, now: Instant) -> String {
        let mut map = self.buckets.lock().expect("limiter poisoned");
        match map.get_mut(key) {
            None => "no data".into(),
            Some(ws) => ws
                .iter_mut()
                .map(|w| {
                    w.prune(now);
                    format!("{}/{} per {}s", w.hits.len(), w.cap(self.share), w.secs)
                })
                .collect::<Vec<_>>()
                .join(", "),
        }
    }
}

/// Tiers listed by one request each (`/challengerleagues`...); every other tier is listed by division and page.
pub fn is_apex(tier: &str) -> bool {
    matches!(
        tier.to_ascii_uppercase().as_str(),
        "CHALLENGER" | "GRANDMASTER" | "MASTER"
    )
}

/// Divisions of a tier below the apex ones.
pub const DIVISIONS: [&str; 4] = ["I", "II", "III", "IV"];

pub struct Riot {
    http: reqwest::Client,
    key: String,
    platform: String,
    region: String,
    limiter: Limiter,
    requests: AtomicU64,
    /// Riot answered 401 or 403: every request fails at once from then on, none is sent with that key again.
    refused: AtomicBool,
}

/// Riot answered 401 or 403: the key is invalid or expired (`/api/health` reports it).
#[derive(Debug)]
pub struct KeyRefused(pub String);

impl std::fmt::Display for KeyRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Riot API refused the key ({}): check that RIOT_API_KEY is valid and not expired",
            self.0
        )
    }
}

impl std::error::Error for KeyRefused {}

impl Riot {
    pub fn new(cfg: &Config) -> Result<Self> {
        let Some(key) = read_key() else {
            set_key_state(KeyState::Missing);
            bail!("no Riot API key (RIOT_API_KEY, or the file named by RIOT_API_KEY_FILE): collection paused");
        };
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .user_agent("pinkward")
            .build()?;
        Ok(Riot {
            http,
            key,
            platform: cfg.platform.clone(),
            region: cfg.region.clone(),
            limiter: Limiter::new(cfg.collect.max_share),
            requests: AtomicU64::new(0),
            refused: AtomicBool::new(false),
        })
    }

    pub fn key_refused(&self) -> bool {
        self.refused.load(Ordering::Relaxed)
    }

    pub fn request_count(&self) -> u64 {
        self.requests.load(Ordering::Relaxed)
    }

    pub fn usage(&self) -> String {
        format!(
            "app on {}: {}",
            self.region,
            self.limiter
                .usage(&format!("{}|app", self.region), Instant::now())
        )
    }

    async fn throttle(&self, keys: &[&str]) {
        loop {
            let wait = self.limiter.reserve(keys, Instant::now());
            if wait.is_zero() {
                return;
            }
            tokio::time::sleep(wait + Duration::from_millis(5)).await;
        }
    }

    /// GET on a routing host. Returns the body untouched, or None on 404.
    async fn get(
        &self,
        host: &str,
        method: &str,
        segments: &[&str],
        query: &[(&str, String)],
    ) -> Result<Option<String>> {
        let mut url = reqwest::Url::parse(&format!("https://{host}.api.riotgames.com/"))?;
        url.path_segments_mut()
            .map_err(|_| anyhow!("bad base url"))?
            .pop_if_empty()
            .extend(segments);
        if !query.is_empty() {
            url.query_pairs_mut()
                .extend_pairs(query.iter().map(|(k, v)| (*k, v.as_str())));
        }
        let app_key = format!("{host}|app");
        let method_key = format!("{host}|{method}");
        let mut failures = 0u32;
        let mut throttled = 0u32;
        loop {
            if self.key_refused() {
                return Err(KeyRefused(format!("earlier request, {method} not sent")).into());
            }
            self.throttle(&[&app_key, &method_key]).await;
            self.requests.fetch_add(1, Ordering::Relaxed);
            let resp = match self
                .http
                .get(url.clone())
                .header("X-Riot-Token", &self.key)
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    failures += 1;
                    if failures >= 3 {
                        return Err(e)
                            .with_context(|| format!("GET {method} failed after 3 attempts"));
                    }
                    tracing::warn!("network error on {method}: {e}; retrying");
                    tokio::time::sleep(Duration::from_secs(2u64.pow(failures))).await;
                    continue;
                }
            };
            let now = Instant::now();
            let h = resp.headers();
            let hv = |n: &str| h.get(n).and_then(|v| v.to_str().ok()).map(str::to_string);
            self.limiter.update(
                &app_key,
                hv("x-app-rate-limit").as_deref(),
                hv("x-app-rate-limit-count").as_deref(),
                now,
            );
            self.limiter.update(
                &method_key,
                hv("x-method-rate-limit").as_deref(),
                hv("x-method-rate-limit-count").as_deref(),
                now,
            );
            let retry_after = hv("retry-after").and_then(|s| s.trim().parse::<f64>().ok());
            let limit_type = hv("x-rate-limit-type").unwrap_or_else(|| "service".into());
            let status = resp.status();
            match status.as_u16() {
                200..=299 => {
                    set_key_state(KeyState::Valid);
                    return Ok(Some(resp.text().await?));
                }
                404 => {
                    set_key_state(KeyState::Valid);
                    return Ok(None);
                }
                429 => {
                    set_key_state(KeyState::Valid);
                    throttled += 1;
                    if throttled > 10 {
                        bail!("still rate limited on {method} after 10 retries");
                    }
                    let secs = retry_after.unwrap_or(1.0).clamp(0.0, 300.0);
                    let until = now + Duration::from_secs_f64(secs) + Duration::from_millis(100);
                    match limit_type.as_str() {
                        "application" => self.limiter.block(&app_key, until),
                        "method" => self.limiter.block(&method_key, until),
                        _ => {}
                    }
                    tracing::warn!(
                        "429 ({limit_type}) on {method}, waiting {secs:.0}s; app {}, method {}",
                        hv("x-app-rate-limit-count").unwrap_or_default(),
                        hv("x-method-rate-limit-count").unwrap_or_default()
                    );
                    tokio::time::sleep_until(until.into()).await;
                }
                401 | 403 => {
                    self.refused.store(true, Ordering::Relaxed);
                    set_key_state(KeyState::Refused);
                    return Err(KeyRefused(format!("{status} on {method}")).into());
                }
                500..=599 => {
                    failures += 1;
                    if failures >= 3 {
                        bail!("{status} on {method} after 3 attempts");
                    }
                    tracing::warn!("{status} on {method}; retrying");
                    tokio::time::sleep(Duration::from_secs(2u64.pow(failures))).await;
                }
                _ => bail!("unexpected status {status} on {method}"),
            }
        }
    }

    /// Account for a Riot ID, as the raw JSON body plus the parsed PUUID.
    pub async fn account(&self, name: &str, tag: &str) -> Result<Option<(String, String)>> {
        let region = self.region.clone();
        let segs = ["riot", "account", "v1", "accounts", "by-riot-id", name, tag];
        let Some(body) = self.get(&region, "account-by-riot-id", &segs, &[]).await? else {
            return Ok(None);
        };
        let v: Value = serde_json::from_str(&body)?;
        let puuid = v["puuid"]
            .as_str()
            .ok_or_else(|| anyhow!("account response without puuid"))?
            .to_string();
        Ok(Some((puuid, body)))
    }

    pub async fn league_entries(&self, puuid: &str) -> Result<Option<String>> {
        let platform = self.platform.clone();
        self.get(
            &platform,
            "league-entries-by-puuid",
            &["lol", "league", "v4", "entries", "by-puuid", puuid],
            &[],
        )
        .await
    }

    /// Every entry of an apex league (`CHALLENGER`, `GRANDMASTER` or `MASTER`) of a ranked queue.
    pub async fn apex_league(&self, tier: &str, queue_type: &str) -> Result<Option<String>> {
        let platform = self.platform.clone();
        let list = format!("{}leagues", tier.to_lowercase());
        self.get(
            &platform,
            &format!("league-{list}"),
            &["lol", "league", "v4", &list, "by-queue", queue_type],
            &[],
        )
        .await
    }

    /// One page (from 1, up to 205 entries) of a tier and division of a ranked queue (`DIAMOND`, `I`): a JSON array
    /// of entries shaped like league-v4 by-puuid. An empty array past the last page.
    pub async fn league_page(
        &self,
        queue_type: &str,
        tier: &str,
        division: &str,
        page: u32,
    ) -> Result<Option<String>> {
        let platform = self.platform.clone();
        self.get(
            &platform,
            "league-entries-by-tier",
            &["lol", "league", "v4", "entries", queue_type, tier, division],
            &[("page", page.to_string())],
        )
        .await
    }

    /// All match ids of a player since `start_time` (epoch seconds), following pagination.
    pub async fn match_ids(&self, puuid: &str, queue: u32, start_time: i64) -> Result<Vec<String>> {
        let region = self.region.clone();
        let mut out = Vec::new();
        let mut start = 0usize;
        loop {
            let q = [
                ("queue", queue.to_string()),
                ("startTime", start_time.to_string()),
                ("start", start.to_string()),
                ("count", "100".to_string()),
            ];
            let segs = ["lol", "match", "v5", "matches", "by-puuid", puuid, "ids"];
            let Some(body) = self.get(&region, "match-ids-by-puuid", &segs, &q).await? else {
                break;
            };
            let ids: Vec<String> = serde_json::from_str(&body).context("match ids response")?;
            let n = ids.len();
            out.extend(ids);
            if n < 100 {
                break;
            }
            start += n;
        }
        Ok(out)
    }

    pub async fn match_body(&self, id: &str) -> Result<Option<String>> {
        let region = self.region.clone();
        self.get(
            &region,
            "match-by-id",
            &["lol", "match", "v5", "matches", id],
            &[],
        )
        .await
    }

    pub async fn timeline(&self, id: &str) -> Result<Option<String>> {
        let region = self.region.clone();
        self.get(
            &region,
            "match-timeline-by-id",
            &["lol", "match", "v5", "matches", id, "timeline"],
            &[],
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_header_pairs() {
        assert_eq!(parse_pairs("100:120,20:1"), vec![(100, 120), (20, 1)]);
        assert_eq!(parse_pairs("3:120"), vec![(3, 120)]);
        assert!(parse_pairs("").is_empty());
        assert_eq!(parse_pairs("x:1,5:10"), vec![(5, 10)]);
    }

    #[test]
    fn starts_at_one_request_per_second() {
        let l = Limiter::new(0.5);
        let t = Instant::now();
        assert!(l.reserve(&["k"], t).is_zero());
        let w = l.reserve(&["k"], t);
        assert!(w > Duration::from_millis(900) && w <= Duration::from_secs(1));
        assert!(l.reserve(&["k"], t + Duration::from_secs(1)).is_zero());
    }

    #[test]
    fn uses_only_max_share_of_each_limit() {
        let l = Limiter::new(0.5);
        let t = Instant::now();
        l.update("k", Some("100:120,20:1"), None, t);
        // 50 per 120 s and 10 per 1 s
        for _ in 0..10 {
            assert!(l.reserve(&["k"], t).is_zero());
        }
        let w = l.reserve(&["k"], t);
        assert!(w > Duration::from_millis(900), "short window blocks: {w:?}");
        let mut now = t;
        let mut sent = 10;
        while sent < 50 {
            now += Duration::from_secs(1);
            for _ in 0..10 {
                assert!(l.reserve(&["k"], now).is_zero());
                sent += 1;
            }
        }
        let w = l.reserve(&["k"], now + Duration::from_secs(1));
        assert!(w > Duration::from_secs(60), "long window blocks: {w:?}");
        assert!(l.reserve(&["k"], t + Duration::from_secs(121)).is_zero());
    }

    #[test]
    fn counts_from_headers_fill_the_window() {
        let l = Limiter::new(0.5);
        let t = Instant::now();
        l.update("k", Some("20:1"), Some("10:1"), t);
        assert!(!l.reserve(&["k"], t).is_zero());
        assert!(l.reserve(&["k"], t + Duration::from_secs(1)).is_zero());
    }

    #[test]
    fn personal_key_limits() {
        // A personal key: 20 requests per second and 100 per 2 minutes per region; at a share of 0.9, 18 and 90.
        let l = Limiter::new(0.9);
        let t = Instant::now();
        l.update("k", Some("20:1,100:120"), None, t);
        let mut sent = 0;
        let mut now = t;
        while now < t + Duration::from_secs(120) {
            while l.reserve(&["k"], now).is_zero() {
                sent += 1;
            }
            now += Duration::from_millis(100);
        }
        assert_eq!(sent, 90);
        let mut per_second = 0;
        while l.reserve(&["other"], t).is_zero() && per_second < 100 {
            per_second += 1;
        }
        assert_eq!(
            per_second, 1,
            "a bucket with no answer yet stays at 1 per second"
        );
    }

    #[test]
    fn block_holds_the_bucket() {
        let l = Limiter::new(1.0);
        let t = Instant::now();
        l.update("k", Some("100:10"), None, t);
        l.block("k", t + Duration::from_secs(5));
        assert!(l.reserve(&["k"], t) >= Duration::from_secs(4));
        assert!(l.reserve(&["other"], t).is_zero());
        assert!(l.reserve(&["k"], t + Duration::from_secs(5)).is_zero());
    }

    #[test]
    fn buckets_are_independent_and_all_must_allow() {
        let l = Limiter::new(1.0);
        let t = Instant::now();
        assert!(l.reserve(&["euw1|app", "euw1|m"], t).is_zero());
        assert!(l.reserve(&["europe|app", "europe|m"], t).is_zero());
        assert!(!l.reserve(&["euw1|app", "euw1|other"], t).is_zero());
        // the refused attempt must not have consumed a slot in the free bucket
        assert!(l.reserve(&["euw1|other"], t).is_zero());
    }
}
