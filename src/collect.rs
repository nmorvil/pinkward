// One collection pass: players, ranks, matches and timelines, flattened to Parquet lots as they arrive
use crate::{
    config::Config,
    db::Db,
    flatten::Batch,
    forget::{self, Forgotten},
    health,
    riot::{self, Riot},
};
use anyhow::Result;
use chrono::Utc;
use duckdb::params;
use futures::stream::{self, StreamExt};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

/// The ranked queue whose leagues are listed.
pub(crate) const QUEUE_TYPE: &str = "RANKED_SOLO_5x5";

struct Row {
    kind: &'static str,
    key: String,
    collected_at: i64,
    body: String,
}

fn now_ts() -> String {
    Utc::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string()
}

fn now_us() -> i64 {
    Utc::now().timestamp_micros()
}

/// Runs a synchronous database helper on the blocking pool: the writer lock may be held by a transform pass, and
/// waiting for it on a tokio worker would stall the API sharing the runtime.
async fn offload<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await?
}

pub(crate) fn init_state(cfg: &Config, db: &Db) -> Result<HashSet<String>> {
    state_tables(db)?;
    adopt_flat_matches(cfg, db)?;
    db.read(|c| {
        let mut stmt = c.prepare("SELECT match_id FROM _state_matches")?;
        let ids = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<HashSet<_>, _>>()?;
        Ok(ids)
    })
}

/// Records as collected the games of the flat tables that `_state_matches` does not list, in the lot that holds
/// them: a data folder copied or restored without its database, or a crash between writing a lot and recording it.
/// Otherwise the collection fetches them again and every model counts them twice. The row count of the Parquet
/// footers is compared first, so a pass with nothing to adopt reads no game.
fn adopt_flat_matches(cfg: &Config, db: &Db) -> Result<()> {
    let dir = cfg.riot_dir().join("riot_matches");
    let any_lot = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|day| {
            std::fs::read_dir(day.path())
                .into_iter()
                .flatten()
                .flatten()
                .any(|f| f.path().extension().is_some_and(|x| x == "parquet"))
        });
    if !any_lot {
        return Ok(());
    }
    let glob = crate::sql::lit(&format!("{}/*/*.parquet", dir.display()));
    db.state(|c| {
        let flat: i64 = c.query_row(
            &format!(
                "SELECT coalesce(sum(num_rows), 0)::BIGINT FROM parquet_file_metadata({glob})"
            ),
            [],
            |r| r.get(0),
        )?;
        let known: i64 = c.query_row("SELECT count(*) FROM _state_matches", [], |r| r.get(0))?;
        if flat <= known {
            return Ok(());
        }
        let adopted = c.execute(
            &format!(
                "INSERT OR IGNORE INTO _state_matches
                 SELECT match_id, max(now()::TIMESTAMP), min(parse_filename(filename))
                 FROM read_parquet({glob}, union_by_name = true, filename = true) GROUP BY match_id"
            ),
            [],
        )?;
        if adopted > 0 {
            tracing::info!(
                "{adopted} games of the flat tables were not in the state: recorded as collected"
            );
        }
        Ok(())
    })
}

pub(crate) fn state_tables(db: &Db) -> Result<()> {
    db.state(|c| {
        c.execute_batch(
            "CREATE TABLE IF NOT EXISTS _state_players(riot_id VARCHAR PRIMARY KEY, puuid VARCHAR, resolved_at TIMESTAMP);
             CREATE TABLE IF NOT EXISTS _state_matches(match_id VARCHAR PRIMARY KEY, collected_at TIMESTAMP, lot VARCHAR);
             CREATE TABLE IF NOT EXISTS _state_match_ids(puuid VARCHAR PRIMARY KEY, listed_at BIGINT);
             CREATE TABLE IF NOT EXISTS _state_leagues(tier VARCHAR PRIMARY KEY, listed_at BIGINT, players BIGINT, requests BIGINT);
             CREATE TABLE IF NOT EXISTS _state_league_players(puuid VARCHAR, tier VARCHAR);",
        )?;
        Ok(())
    })
}

/// Writes the flattened batch as one Parquet lot per table (`riot/<table>/date=<day>/lot-<ts>.parquet`),
/// then records `matches` as collected: after a crash in between, the next pass adopts them (`adopt_flat_matches`).
async fn flush(cfg: &Config, db: &Db, batch: &mut Batch, matches: &mut Vec<String>) -> Result<()> {
    if batch.is_empty() && matches.is_empty() {
        return Ok(());
    }
    let now = Utc::now();
    let name = format!("lot-{}.parquet", now.format("%Y%m%dT%H%M%S%3f"));
    let day = now.format("%Y-%m-%d").to_string();
    let files = batch.write(&cfg.riot_dir(), &day, &name)?;
    let name_db = name.clone();
    let matches_db = matches.clone();
    db.state_async(move |c| {
        crate::db::transaction(c, || {
            let mut st = c.prepare(
                "INSERT OR IGNORE INTO _state_matches VALUES (?, CAST(? AS TIMESTAMP), ?)",
            )?;
            let ts = now_ts();
            for m in matches_db.iter() {
                st.execute(params![m, ts, name_db])?;
            }
            Ok(())
        })
    })
    .await?;
    tracing::info!(
        "lot {name} written ({} matches, {} files)",
        matches.len(),
        files.len()
    );
    *batch = Batch::default();
    matches.clear();
    Ok(())
}

async fn cached_puuid(db: &Db, riot_id: &str) -> Result<Option<String>> {
    let riot_id = riot_id.to_string();
    db.read_async(move |c| {
        let mut stmt = c.prepare("SELECT puuid FROM _state_players WHERE riot_id = ?")?;
        let mut rows = stmt.query(params![riot_id])?;
        Ok(match rows.next()? {
            Some(r) => Some(r.get::<_, String>(0)?),
            None => None,
        })
    })
    .await
}

/// Data Dragon item list of the latest game version, flattened to `riot_items`, only when that version
/// has not been collected yet. Static data: no API key and no rate limit. Returns the version when it was new.
pub async fn refresh_items(cfg: &Config, db: &Db) -> Result<Option<String>> {
    const BASE: &str = "https://ddragon.leagueoflegends.com";
    db.state_async(|c| {
        c.execute_batch(
            "CREATE TABLE IF NOT EXISTS _state_items(version VARCHAR PRIMARY KEY, collected_at TIMESTAMP, lot VARCHAR)",
        )?;
        Ok(())
    })
    .await?;
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .user_agent("pinkward")
        .build()?;
    let versions = http
        .get(format!("{BASE}/api/versions.json"))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let versions: Vec<String> = serde_json::from_str(&versions)?;
    let Some(version) = versions.into_iter().next() else {
        return Ok(None);
    };
    let version_q = version.clone();
    let known = db
        .read_async(move |c| {
            Ok(c.query_row(
                "SELECT count(*) FROM _state_items WHERE version = ?",
                [&version_q],
                |r| r.get::<_, i64>(0),
            )? > 0)
        })
        .await?;
    if known {
        return Ok(None);
    }
    let doc = http
        .get(format!("{BASE}/cdn/{version}/data/en_US/item.json"))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let doc: serde_json::Value = serde_json::from_str(&doc)?;
    let mut batch = Batch::default();
    batch.add_value("items", &version, now_us(), &doc)?;
    let now = Utc::now();
    let name = format!("items-{version}-{}.parquet", now.format("%Y%m%dT%H%M%S%3f"));
    let day = now.format("%Y-%m-%d").to_string();
    batch.write(&cfg.riot_dir(), &day, &name)?;
    let version_db = version.clone();
    db.state_async(move |c| {
        c.execute(
            "INSERT OR IGNORE INTO _state_items VALUES (?, CAST(? AS TIMESTAMP), ?)",
            params![version_db, now_ts(), name],
        )?;
        Ok(())
    })
    .await?;
    tracing::info!("items of Data Dragon {version} written");
    Ok(Some(version))
}

/// The collection stopped, or did not start, for lack of disk space (`[storage] min_free_gb`). Nothing is deleted:
/// it resumes once space is freed.
#[derive(Debug)]
pub struct DiskLow;

impl std::fmt::Display for DiskLow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("collection paused: less free disk space than [storage] min_free_gb")
    }
}

impl std::error::Error for DiskLow {}

pub async fn run_once(cfg: &Config, db: &Db) -> Result<()> {
    if !health::disk_allows_collection() {
        return Err(DiskLow.into());
    }
    if let Err(e) = refresh_items(cfg, db).await {
        tracing::warn!("Data Dragon items not refreshed: {e:#}");
    }
    let db_bg = db.clone();
    let forgotten = offload(move || forget::load(&db_bg)).await?;
    let riot = Riot::new(cfg)?;
    let (cfg_bg, db_bg) = (cfg.clone(), db.clone());
    let mut seen = offload(move || init_state(&cfg_bg, &db_bg)).await?;
    let started = Instant::now();
    let pass_start = Utc::now().timestamp();
    let since = pass_start - i64::from(cfg.collect.history_days) * 86_400;
    let lot_size = cfg.collect.lot_size.max(1);
    let width = cfg.collect.concurrency.max(1);
    let mut batch = Batch::default();
    let mut pending: Vec<String> = Vec::new();
    let mut new_total = 0usize;
    let mut listed: Vec<(String, i64)> = Vec::new();

    let res: Result<()> = async {
        // 1. players: the tracked Riot IDs, every player of the apex leagues, then a share of the other leagues
        let mut targets: Vec<Target> = cfg
            .collect
            .players
            .iter()
            .filter(|id| !forgotten.riot_id(id))
            .cloned()
            .map(Target::RiotId)
            .collect();
        let apex: Vec<String> = list_leagues(cfg, db, &riot, false)
            .await?
            .into_iter()
            .filter(|p| !forgotten.puuid(p))
            .collect();
        let in_leagues = apex.len();
        let (cfg_bg, db_bg, apex_bg) = (cfg.clone(), db.clone(), apex.clone());
        let crawl: Vec<String> =
            offload(move || crawl_candidates(&cfg_bg, &db_bg, cfg_bg.collect.crawl_per_pass, &apex_bg))
                .await?
                .into_iter()
                .filter(|p| !forgotten.puuid(p))
                .collect();
        let crawled = crawl.len();
        targets.extend(apex.into_iter().chain(crawl).map(Target::Puuid));
        let total = targets.len();
        tracing::info!(
            "collection pass: {} tracked players, {in_leagues} apex league players, {crawled} players of the other leagues, {} matches already known",
            cfg.collect.players.len(),
            seen.len()
        );
        let db_bg = db.clone();
        let listed_at = offload(move || listed_since(&db_bg)).await?;
        let players = stream::iter(targets.into_iter().enumerate())
            .map(|(i, target)| {
                let riot = &riot;
                let listed_at = &listed_at;
                let forgotten = &forgotten;
                async move {
                    let r = if riot.key_refused() {
                        Ok(None)
                    } else {
                        player(cfg, db, riot, &target, since, listed_at, forgotten).await
                    };
                    (i, target, r)
                }
            })
            .buffer_unordered(width)
            .inspect({
                let done = std::sync::atomic::AtomicUsize::new(0);
                move |_| {
                    let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                    if n.is_multiple_of(1000) {
                        tracing::info!("{n}/{total} players listed");
                    }
                }
            })
            .collect::<Vec<_>>()
            .await;
        if riot.key_refused() {
            anyhow::bail!("Riot API refused the key while listing players: collection paused until it is replaced");
        }
        let mut queue: Vec<String> = Vec::new();
        let mut seen_players = HashSet::new();
        for (i, target, r) in players {
            // One player failing (a 5xx after retries) must not lose the listing of thousands of others.
            let (account, league, puuid, ids) = match r {
                Ok(Some(data)) => data,
                Ok(None) => continue,
                Err(e) => {
                    tracing::warn!("{target}: skipped: {e:#}");
                    continue;
                }
            };
            if !seen_players.insert(puuid.clone()) {
                continue;
            }
            for r in account.into_iter().chain(league) {
                if let Err(e) = batch.add(r.kind, &r.key, r.collected_at, &r.body) {
                    tracing::warn!("{target}: {e:#}");
                }
            }
            let fresh: Vec<String> = ids
                .into_iter()
                .filter(|id| seen.insert(id.clone()))
                .collect();
            if matches!(target, Target::RiotId(_)) || !fresh.is_empty() {
                tracing::info!("[{}/{total}] {target}: {} new matches", i + 1, fresh.len());
            }
            listed.push((puuid, pass_start));
            queue.extend(fresh);
        }
        // Per player, a refused key was only a skipped player: the pass stops here instead of collecting nothing.
        if riot.key_refused() {
            return Err(riot::KeyRefused("while listing the players".into()).into());
        }
        tracing::info!("{} matches to fetch", queue.len());

        // 2. matches and timelines, many in flight; the limiter sets the pace
        let mut fetches = stream::iter(queue)
            .map(|id| {
                let riot = &riot;
                async move {
                    let (m, t) = tokio::try_join!(riot.match_body(&id), riot.timeline(&id))?;
                    anyhow::Ok((id, m, t))
                }
            })
            .buffer_unordered(width);
        while let Some(r) = fetches.next().await {
            let (id, m, t) = r?;
            let (Some(m), Some(t)) = (m, t) else {
                tracing::warn!("{id}: match or timeline not found, skipped");
                continue;
            };
            let (Ok(mut m), Ok(mut t)) = (
                serde_json::from_str::<serde_json::Value>(&m),
                serde_json::from_str::<serde_json::Value>(&t),
            ) else {
                tracing::warn!("{id}: invalid JSON, skipped");
                continue;
            };
            forget::scrub(&mut m, &mut t, &forgotten);
            let ts = now_us();
            batch.add_value("match", &id, ts, &m)?;
            batch.add_value("timeline", &id, ts, &t)?;
            pending.push(id);
            new_total += 1;
            if pending.len() >= lot_size {
                flush(cfg, db, &mut batch, &mut pending).await?;
                log_rate(&riot, started);
                if !health::disk_allows_collection() {
                    return Err(DiskLow.into());
                }
            }
        }
        Ok(())
    }
    .await;

    // keep complete matches even when the pass failed midway
    flush(cfg, db, &mut batch, &mut pending).await?;
    res?;
    // Only after a complete pass: next time, list only the matches played since (minus a margin).
    db.state_async(move |c| {
        crate::db::transaction(c, || {
            let mut st = c.prepare("INSERT OR REPLACE INTO _state_match_ids VALUES (?, ?)")?;
            for (puuid, at) in &listed {
                st.execute(params![puuid, at])?;
            }
            Ok(())
        })
    })
    .await?;
    health::collected(new_total as u64);
    tracing::info!(
        "pass done: {new_total} new matches in {}",
        fmt_dur(started.elapsed())
    );
    log_rate(&riot, started);
    Ok(())
}

type PlayerData = (Option<Row>, Option<Row>, String, Vec<String>);

/// A player to collect: a tracked Riot ID (rank fetched), or a PUUID found in a league list (rank already known).
enum Target {
    RiotId(String),
    Puuid(String),
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Target::RiotId(id) => f.write_str(id),
            Target::Puuid(p) => write!(f, "{}…", p.chars().take(12).collect::<String>()),
        }
    }
}

fn listed_since(db: &Db) -> Result<std::collections::HashMap<String, i64>> {
    db.read(|c| {
        let mut st = c.prepare("SELECT puuid, listed_at FROM _state_match_ids")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    })
}

/// Players of the non-apex `leagues` (their latest complete list) whose match list is due: never listed first (the
/// most often met in the collected games first), then the longest since listed. Apex players (`exclude`) are listed
/// at every pass anyway.
fn crawl_candidates(cfg: &Config, db: &Db, n: usize, exclude: &[String]) -> Result<Vec<String>> {
    let tiers: Vec<String> = cfg
        .collect
        .leagues
        .iter()
        .filter(|t| !riot::is_apex(t))
        .map(|t| crate::sql::lit(&t.to_ascii_uppercase()))
        .collect();
    if n == 0 || tiers.is_empty() {
        return Ok(vec![]);
    }
    let dir = cfg.riot_dir().join("riot_participants");
    let met = if dir.exists() {
        let glob = crate::sql::path(&dir.join("**").join("*.parquet"));
        format!(
            "SELECT puuid, count(*) AS met FROM read_parquet({glob}, union_by_name = true, hive_partitioning = false)
             WHERE puuid IN (SELECT puuid FROM l) GROUP BY puuid"
        )
    } else {
        "SELECT NULL::VARCHAR AS puuid, 0 AS met WHERE false".to_string()
    };
    let exclude: HashSet<&str> = exclude.iter().map(String::as_str).collect();
    let rows: Vec<String> = db.read(|c| {
        let mut st = c.prepare(&format!(
            "WITH l AS (SELECT DISTINCT puuid FROM _state_league_players WHERE tier IN ({}))
             SELECT l.puuid FROM l
             LEFT JOIN _state_match_ids s USING (puuid)
             LEFT JOIN ({met}) p USING (puuid)
             ORDER BY s.listed_at NULLS FIRST, coalesce(p.met, 0) DESC, l.puuid
             LIMIT {}",
            tiers.join(", "),
            n + exclude.len()
        ))?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    })?;
    Ok(rows
        .into_iter()
        .filter(|p| !exclude.contains(p.as_str()))
        .take(n)
        .collect())
}

/// Lists the configured leagues of the ranked solo queue: the apex tiers every time, the others when `force` or
/// when their last complete list is older than `league_refresh_hours`. Every entry becomes a `riot_league` row; the
/// rows are written as a lot of their own before `_state_leagues` records the list as complete, so that `prune`
/// never trusts a list that is not on disk. Returns the players of the apex tiers.
pub async fn list_leagues(cfg: &Config, db: &Db, riot: &Riot, force: bool) -> Result<Vec<String>> {
    let db_bg = db.clone();
    offload(move || state_tables(&db_bg)).await?;
    let db_bg = db.clone();
    let forgotten = offload(move || forget::load(&db_bg)).await?;
    let started = now_us();
    let refresh_us = i64::try_from(cfg.collect.league_refresh_hours)
        .unwrap_or(i64::MAX / 3_600_000_000)
        .saturating_mul(3_600_000_000);
    let mut batch = Batch::default();
    let mut apex = Vec::new();
    let mut done: Vec<(String, Vec<String>, u64)> = Vec::new();
    for tier in &cfg.collect.leagues {
        let tier = tier.to_ascii_uppercase();
        if riot::is_apex(&tier) {
            let puuids = apex_league(riot, &tier, &mut batch, &forgotten).await?;
            apex.extend(puuids.iter().cloned());
            done.push((tier, puuids, 1));
            continue;
        }
        let tier_q = tier.clone();
        let last: Option<i64> = db
            .read_async(move |c| {
                Ok(c.query_row(
                    "SELECT max(listed_at) FROM _state_leagues WHERE tier = ?",
                    [&tier_q],
                    |r| r.get(0),
                )?)
            })
            .await?;
        if !force && last.is_some_and(|t| started - t < refresh_us) {
            continue;
        }
        let t = Instant::now();
        match division_league(riot, &tier, &mut batch, &forgotten).await {
            Ok((puuids, requests)) => {
                tracing::info!(
                    "league {tier}: {} players, {requests} requests in {}",
                    puuids.len(),
                    fmt_dur(t.elapsed())
                );
                done.push((tier, puuids, requests));
            }
            // The previous list stays in use; the entries read so far are still written.
            Err(e) => tracing::warn!("league {tier} not listed: {e:#}"),
        }
    }
    let mut no_matches = Vec::new();
    flush(cfg, db, &mut batch, &mut no_matches).await?;
    db.state_async(move |c| {
        c.execute_batch("BEGIN;")?;
        let res = (|| -> Result<()> {
            for (tier, puuids, requests) in &done {
                c.execute(
                    "INSERT OR REPLACE INTO _state_leagues VALUES (?, ?, ?, ?)",
                    params![tier, started, puuids.len() as i64, *requests as i64],
                )?;
                if riot::is_apex(tier) {
                    continue;
                }
                c.execute("DELETE FROM _state_league_players WHERE tier = ?", [tier])?;
                let unique: HashSet<&String> = puuids.iter().collect();
                let mut app = c.appender("_state_league_players")?;
                app.append_rows(unique.into_iter().map(|p| [p.as_str(), tier.as_str()]))?;
                app.flush()?;
            }
            Ok(())
        })();
        c.execute_batch(if res.is_ok() { "COMMIT;" } else { "ROLLBACK;" })?;
        res
    })
    .await?;
    Ok(apex)
}

/// One `league` row per entry, shaped like league-v4 by-puuid (with tier and queue).
fn add_entry(
    batch: &mut Batch,
    ts: i64,
    entry: serde_json::Value,
    forgotten: &Forgotten,
) -> Result<Option<String>> {
    let Some(puuid) = entry["puuid"].as_str().map(str::to_string) else {
        return Ok(None);
    };
    if forgotten.puuid(&puuid) {
        return Ok(None);
    }
    batch.add_value("league", &puuid, ts, &serde_json::Value::Array(vec![entry]))?;
    Ok(Some(puuid))
}

/// Every player of an apex league.
async fn apex_league(
    riot: &Riot,
    tier: &str,
    batch: &mut Batch,
    forgotten: &Forgotten,
) -> Result<Vec<String>> {
    let Some(body) = riot.apex_league(tier, QUEUE_TYPE).await? else {
        tracing::warn!("league {tier} not found");
        return Ok(vec![]);
    };
    let v: serde_json::Value = serde_json::from_str(&body)?;
    let ts = now_us();
    let mut puuids = Vec::new();
    for e in v["entries"].as_array().into_iter().flatten() {
        let mut entry = e.clone();
        entry["tier"] = v["tier"].clone();
        entry["queueType"] = v["queue"].clone();
        entry["leagueId"] = v["leagueId"].clone();
        puuids.extend(add_entry(batch, ts, entry, forgotten)?);
    }
    tracing::info!("league {tier}: {} players", puuids.len());
    Ok(puuids)
}

/// Every player of a tier below the apex, division by division and page by page (until an empty page). Returns the
/// players and the number of requests.
async fn division_league(
    riot: &Riot,
    tier: &str,
    batch: &mut Batch,
    forgotten: &Forgotten,
) -> Result<(Vec<String>, u64)> {
    let mut puuids = Vec::new();
    let mut requests = 0u64;
    for division in riot::DIVISIONS {
        for page in 1.. {
            requests += 1;
            let Some(body) = riot.league_page(QUEUE_TYPE, tier, division, page).await? else {
                break;
            };
            let v: serde_json::Value = serde_json::from_str(&body)?;
            let entries = v.as_array().cloned().unwrap_or_default();
            if entries.is_empty() {
                break;
            }
            let ts = now_us();
            for mut e in entries {
                if e["tier"].is_null() {
                    e["tier"] = tier.into();
                }
                if e["queueType"].is_null() {
                    e["queueType"] = QUEUE_TYPE.into();
                }
                puuids.extend(add_entry(batch, ts, e, forgotten)?);
            }
        }
    }
    Ok((puuids, requests))
}

/// Account (resolved once, then cached), current rank and match ids of one player. Match ids are listed from
/// the last complete pass (minus an hour), or over `history_days` the first time.
async fn player(
    cfg: &Config,
    db: &Db,
    riot: &Riot,
    target: &Target,
    since: i64,
    listed_at: &std::collections::HashMap<String, i64>,
    forgotten: &Forgotten,
) -> Result<Option<PlayerData>> {
    let (account, league, puuid) = match target {
        Target::Puuid(p) => {
            if forgotten.puuid(p) {
                return Ok(None);
            }
            (None, None, p.clone())
        }
        Target::RiotId(riot_id) => {
            if forgotten.riot_id(riot_id) {
                return Ok(None);
            }
            let Some((name, tag)) = riot_id.rsplit_once('#') else {
                tracing::warn!("skipping {riot_id:?}: expected name#tag");
                return Ok(None);
            };
            let mut account = None;
            let puuid = match cached_puuid(db, riot_id).await? {
                Some(p) => {
                    if forgotten.puuid(&p) {
                        return Ok(None);
                    }
                    p
                }
                None => match riot.account(name, tag).await? {
                    Some((puuid, body)) => {
                        if forgotten.puuid(&puuid) {
                            return Ok(None);
                        }
                        account = Some(Row {
                            kind: "account",
                            key: puuid.clone(),
                            collected_at: now_us(),
                            body,
                        });
                        let (riot_id_db, puuid_db) = (riot_id.to_string(), puuid.clone());
                        db.state_async(move |c| {
                            c.execute(
                                "INSERT OR REPLACE INTO _state_players VALUES (?, ?, now())",
                                params![riot_id_db, puuid_db],
                            )?;
                            Ok(())
                        })
                        .await?;
                        puuid
                    }
                    None => {
                        tracing::warn!("{riot_id}: account not found, skipped");
                        return Ok(None);
                    }
                },
            };
            let league = riot.league_entries(&puuid).await?.map(|body| Row {
                kind: "league",
                key: puuid.clone(),
                collected_at: now_us(),
                body,
            });
            (account, league, puuid)
        }
    };
    let start = listed_at
        .get(&puuid)
        .map_or(since, |&t| (t - 3600).max(since));
    let ids = riot.match_ids(&puuid, cfg.collect.queue, start).await?;
    Ok(Some((account, league, puuid, ids)))
}

fn log_rate(riot: &Riot, started: Instant) {
    let n = riot.request_count();
    let secs = started.elapsed().as_secs_f64().max(1.0);
    tracing::info!(
        "{n} requests so far ({:.2} req/s); {}",
        n as f64 / secs,
        riot.usage()
    );
}

fn fmt_dur(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}m{:02}s", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crawl_reads_only_league_players_never_read_first() {
        let dir = std::env::temp_dir().join(format!("pinkward-crawl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg: Config = toml::from_str(&format!(
            "platform = \"euw1\"\nregion = \"europe\"\n
             [collect]\nqueue = 420\nhistory_days = 30\nmax_share = 0.5\nlot_size = 100\ninterval_minutes = 30\nleagues = [\"MASTER\", \"diamond\"]\ncrawl_per_pass = 3\n
             [storage]\ndir = {:?}\n
             [serve]\naddr = \"127.0.0.1:0\"\n",
            dir.display().to_string()
        ))
        .unwrap();
        let db = Db::open(&cfg).unwrap();
        state_tables(&db).unwrap();
        // A player met in the games (not in a league) is never read; apex players are read at every pass anyway.
        let mut b = Batch::default();
        let m = serde_json::json!({"info": {"participants": [{"puuid": "d2"}, {"puuid": "d2b"}, {"puuid": "stranger"}]}});
        b.add_value("match", "EUW1_1", 1, &m).unwrap();
        let m =
            serde_json::json!({"info": {"participants": [{"puuid": "d2"}, {"puuid": "stranger"}]}});
        b.add_value("match", "EUW1_2", 1, &m).unwrap();
        b.write(&cfg.riot_dir(), "2026-12-14", "lot-1.parquet")
            .unwrap();
        db.state(|c| {
            c.execute_batch(
                "INSERT INTO _state_league_players VALUES ('d1', 'DIAMOND'), ('d2', 'DIAMOND'), ('d2b', 'DIAMOND'),
                    ('old', 'DIAMOND'), ('older', 'DIAMOND'), ('apex', 'DIAMOND'), ('m', 'MASTER'), ('e', 'EMERALD');
                 INSERT INTO _state_match_ids VALUES ('old', 200), ('older', 100), ('stranger', 1);",
            )?;
            Ok(())
        })
        .unwrap();
        let apex = vec!["apex".to_string()];
        assert_eq!(
            crawl_candidates(&cfg, &db, 3, &apex).unwrap(),
            ["d2", "d2b", "d1"]
        );
        assert_eq!(
            crawl_candidates(&cfg, &db, 10, &apex).unwrap(),
            ["d2", "d2b", "d1", "older", "old"]
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn games_of_the_flat_tables_missing_from_the_state_are_adopted() {
        let dir = std::env::temp_dir().join(format!("pinkward-adopt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg: Config = toml::from_str(&format!(
            "platform = \"euw1\"\nregion = \"europe\"\n[collect]\nqueue = 420\nhistory_days = 30\nmax_share = 0.5\nlot_size = 100\ninterval_minutes = 30\n[storage]\ndir = {:?}\n[serve]\naddr = \"127.0.0.1:0\"\n",
            dir.display().to_string()
        ))
        .unwrap();
        let db = Db::open(&cfg).unwrap();
        assert!(
            init_state(&cfg, &db).unwrap().is_empty(),
            "no flat table yet"
        );
        let mut b = Batch::default();
        for id in ["EUW1_1", "EUW1_2"] {
            b.add_value(
                "match",
                id,
                1,
                &serde_json::json!({"info": {"participants": []}}),
            )
            .unwrap();
        }
        b.write(&cfg.riot_dir(), "2026-12-14", "lot-1.parquet")
            .unwrap();
        // a database lost or never copied: the games already on disk are not collected again
        let seen = init_state(&cfg, &db).unwrap();
        assert_eq!(
            seen,
            HashSet::from(["EUW1_1".to_string(), "EUW1_2".to_string()])
        );
        let lot: String = db
            .read(|c| Ok(c.query_row("SELECT min(lot) FROM _state_matches", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(lot, "lot-1.parquet");
        assert_eq!(
            init_state(&cfg, &db).unwrap().len(),
            2,
            "nothing more on the next pass"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
