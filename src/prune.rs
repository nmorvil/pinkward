//! `pinkward prune`: removes from the flat tables the games where no player belongs to one of the configured
//! `leagues` (in `riot_league`, ranked solo, at any date), or the games older than a number of days (retention), and
//! keeps the models and the state consistent.

use crate::{
    collect::{state_tables, QUEUE_TYPE},
    config::Config,
    db::Db,
    flatten::DEFS,
    sql::{lit, path},
    transform::{list_lots, riot_views, table_exists},
};
use anyhow::{bail, Context, Result};
use duckdb::Connection;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Instant,
};

/// Which games go.
#[derive(Clone, Copy, Debug)]
pub enum Criterion {
    /// No participant of one of `[collect] leagues`.
    Leagues,
    /// Started more than this many days ago.
    OlderThanDays(u64),
}

/// The automatic retention waits until the oldest game is this many days past `retention_days`: every prune is
/// followed by a full rebuild of the models, so it should not happen at every pass.
pub const RETENTION_SLACK_DAYS: u64 = 7;

/// The tiers whose players make a game worth keeping: `[collect] leagues`.
fn kept_tiers(cfg: &Config) -> Vec<String> {
    let mut tiers: Vec<String> = cfg
        .collect
        .leagues
        .iter()
        .map(|t| t.trim().to_ascii_uppercase())
        .filter(|t| !t.is_empty())
        .collect();
    tiers.sort();
    tiers.dedup();
    tiers
}

/// Refuses to prune on a partial picture of the leagues: every tier must have been listed completely (the collector
/// or `pinkward leagues` records it in `_state_leagues` once the rows are on disk) and must have rows in `riot_league`.
/// Without that, the games of the players of a tier never listed would all go.
fn guard(conn: &Connection, tiers: &[String]) -> Result<()> {
    if tiers.is_empty() {
        bail!("[collect] leagues is empty: nothing says which games to keep");
    }
    for tier in tiers {
        let listed: i64 = conn.query_row(
            "SELECT count(*) FROM _state_leagues WHERE tier = ?",
            [tier],
            |r| r.get(0),
        )?;
        if listed == 0 {
            bail!("league {tier} has never been listed completely: run `pinkward leagues` first (nothing was removed)");
        }
        let rows: i64 = conn.query_row(
            "SELECT count(*) FROM riot_league WHERE queueType = ? AND upper(tier) = ?",
            [QUEUE_TYPE, tier.as_str()],
            |r| r.get(0),
        )?;
        if rows == 0 {
            bail!(
                "riot_league has no {tier} row: run `pinkward leagues` first (nothing was removed)"
            );
        }
    }
    Ok(())
}

/// `_prune(match_id)`: the games where no participant ever had a ranked solo entry of one of `tiers`, plus the games
/// of an earlier prune that are still on disk (an interrupted run).
fn select(conn: &Connection, tiers: &[String]) -> Result<()> {
    let list = tiers.iter().map(|t| lit(t)).collect::<Vec<_>>().join(", ");
    conn.execute_batch(&format!(
        "CREATE OR REPLACE TEMP TABLE _kept AS
             SELECT DISTINCT puuid FROM riot_league WHERE queueType = {} AND upper(tier) IN ({list});
         CREATE OR REPLACE TEMP TABLE _prune AS
             SELECT p.match_id FROM riot_participants p LEFT JOIN _kept k ON k.puuid = p.puuid
             GROUP BY p.match_id HAVING count(k.puuid) = 0
             UNION SELECT match_id FROM _state_pruned;",
        lit(QUEUE_TYPE)
    ))?;
    Ok(())
}

/// `_prune(match_id)`: the games started before `days` ago, plus those of an earlier prune still on disk.
fn select_older(conn: &Connection, days: u64) -> Result<()> {
    let cutoff = days_ago_ms(days);
    conn.execute_batch(&format!(
        "CREATE OR REPLACE TEMP TABLE _prune AS
             SELECT DISTINCT match_id FROM riot_matches WHERE gameStartTimestamp < {cutoff}
             UNION SELECT match_id FROM _state_pruned;"
    ))?;
    Ok(())
}

/// Epoch ms `days` days ago (computed here: the bundled DuckDB has no time zone arithmetic on `now()`).
fn days_ago_ms(days: u64) -> i64 {
    chrono::Utc::now().timestamp_millis() - days as i64 * 86_400_000
}

/// The start of the oldest game on disk (epoch ms), read from the `riot_matches` lots alone.
fn oldest_game(conn: &Connection, riot: &Path) -> Result<Option<i64>> {
    let dir = riot.join("riot_matches");
    if !dir.exists() {
        return Ok(None);
    }
    let glob = dir.join("**").join("*.parquet");
    Ok(conn.query_row(
        &format!(
            "SELECT min(gameStartTimestamp) FROM read_parquet({}, union_by_name = true, hive_partitioning = false)",
            path(&glob)
        ),
        [],
        |r| r.get(0),
    )?)
}

/// `[storage] retention_days` in `run` and `collect --watch`: prunes the games older than it once the oldest is
/// `RETENTION_SLACK_DAYS` past it.
pub fn retention(cfg: &Config, db: &Db) -> Result<()> {
    let days = cfg.storage.retention_days;
    if days == 0 {
        return Ok(());
    }
    let riot = cfg.riot_dir();
    let oldest = db.write(|conn| oldest_game(conn, &riot))?;
    let Some(oldest) = oldest else { return Ok(()) };
    let due = days_ago_ms(days + RETENTION_SLACK_DAYS);
    if oldest >= due {
        return Ok(());
    }
    tracing::info!(retention_days = days, "games past the retention: pruning");
    run(cfg, db, false, Criterion::OlderThanDays(days))
}

/// One file holding games to remove.
struct Touch {
    table: &'static str,
    path: PathBuf,
    rows: i64,
    gone: i64,
    bytes: u64,
}

/// The files of every flat table keyed by match that hold games of `_prune`.
fn plan(conn: &Connection, riot: &Path, lots: &[String]) -> Result<Vec<Touch>> {
    let mut out = vec![];
    for d in DEFS.iter().filter(|d| d.seed.starts_with("match_id ")) {
        if !lots.iter().any(|l| l.starts_with(&format!("{}/", d.name))) {
            continue;
        }
        let glob = riot.join(d.name).join("**").join("*.parquet");
        let mut stmt = conn.prepare(&format!(
            "SELECT t.filename, count(*), count(x.match_id)
             FROM read_parquet({}, union_by_name = true, hive_partitioning = false, filename = true) t
             LEFT JOIN _prune x ON x.match_id = t.match_id
             GROUP BY t.filename HAVING count(x.match_id) > 0 ORDER BY t.filename",
            path(&glob)
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        for row in rows {
            let (file, rows, gone) = row?;
            let path = PathBuf::from(file);
            let bytes = std::fs::metadata(&path)
                .with_context(|| format!("reading {}", path.display()))?
                .len();
            out.push(Touch {
                table: d.name,
                path,
                rows,
                gone,
                bytes,
            });
        }
    }
    Ok(out)
}

/// Rewrites each file without the pruned games (aside, then renamed over it: readers see the old file or the new
/// one), or deletes it when nothing is left. The participants go last: an interrupted run finds its games again
/// through `_state_pruned`, and the criterion still sees the participants of the games it has not finished.
fn apply(conn: &Connection, touched: &[Touch]) -> Result<u64> {
    let mut after = 0u64;
    let order = |t: &Touch| (t.table == "riot_participants", t.path.clone());
    let mut todo: Vec<&Touch> = touched.iter().collect();
    todo.sort_by_key(|t| order(t));
    for t in todo {
        if t.gone >= t.rows {
            std::fs::remove_file(&t.path)?;
            continue;
        }
        let tmp = t.path.with_extension("parquet.tmp");
        conn.execute_batch(&format!(
            "COPY (SELECT * EXCLUDE (file_row_number)
                   FROM read_parquet({}, hive_partitioning = false, file_row_number = true)
                   WHERE match_id NOT IN (SELECT match_id FROM _state_pruned)
                   ORDER BY file_row_number)
             TO {} (FORMAT parquet, COMPRESSION zstd, ROW_GROUP_SIZE 122880)",
            path(&t.path),
            path(&tmp)
        ))
        .with_context(|| format!("rewriting {}", t.path.display()))?;
        std::fs::rename(&tmp, &t.path)?;
        after += std::fs::metadata(&t.path)?.len();
    }
    Ok(after)
}

/// The models computed so far: an incremental model (it has computed lots) loses the rows of the pruned games and
/// its generation moves, so that the metrics reading it are computed again; a complete model is rebuilt by the next
/// pass. A fit keeps its coefficients until it is refitted. Only the games whose models were not cleaned yet
/// (`models_done`) count: a run that removes nothing moves nothing. Returns the incremental and complete models touched.
fn models(conn: &Connection) -> Result<(usize, usize)> {
    let pending: i64 = conn.query_row(
        "SELECT count(*) FROM _state_pruned WHERE NOT models_done",
        [],
        |r| r.get(0),
    )?;
    if pending == 0 {
        return Ok((0, 0));
    }
    if !table_exists(conn, "_state_models")? {
        conn.execute_batch("UPDATE _state_pruned SET models_done = true WHERE NOT models_done")?;
        return Ok((0, 0));
    }
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS _state_lots(model VARCHAR, lot VARCHAR, PRIMARY KEY (model, lot));
         CREATE TABLE IF NOT EXISTS _state_fit(model VARCHAR PRIMARY KEY, input_rows BIGINT);
         CREATE TABLE IF NOT EXISTS _state_gen(model VARCHAR PRIMARY KEY, gen BIGINT, ver BIGINT);",
    )?;
    let names: Vec<(String, bool, bool)> = {
        let mut st = conn.prepare(
            "SELECT m.model, EXISTS (SELECT 1 FROM _state_lots l WHERE l.model = m.model),
                    EXISTS (SELECT 1 FROM _state_fit f WHERE f.model = m.model)
             FROM _state_models m ORDER BY m.model",
        )?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    let (mut incremental, mut complete) = (0, 0);
    conn.execute_batch("BEGIN")?;
    let res = (|| -> Result<()> {
        for (model, inc, fit) in &names {
            if !table_exists(conn, model)? {
                continue;
            }
            if *inc {
                // Computed again from every lot: a model keyed by player (profiles) holds aggregates of the removed games
                // that no game key can delete, and a prune is rare enough for a full rebuild.
                conn.execute("DELETE FROM _state_models WHERE model = ?", [model])?;
                conn.execute("DELETE FROM _state_lots WHERE model = ?", [model])?;
                conn.execute(
                    "INSERT INTO _state_gen VALUES (?, 1, 1) ON CONFLICT (model) DO UPDATE SET gen = _state_gen.gen + 1, ver = _state_gen.ver + 1",
                    [model],
                )?;
                incremental += 1;
            } else if !fit {
                conn.execute("DELETE FROM _state_models WHERE model = ?", [model])?;
                complete += 1;
            }
        }
        conn.execute_batch("UPDATE _state_pruned SET models_done = true WHERE NOT models_done")?;
        Ok(())
    })();
    conn.execute_batch(if res.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
    res?;
    Ok((incremental, complete))
}

fn gb(bytes: u64) -> String {
    format!("{:.2} GB", bytes as f64 / 1e9)
}

/// Stop the collection first: the database is locked by the process that uses it, so `Db::open` refuses to run
/// next to a collector on the same directory.
pub fn run(cfg: &Config, db: &Db, dry_run: bool, criterion: Criterion) -> Result<()> {
    let started = Instant::now();
    let riot = cfg.riot_dir();
    let tiers = kept_tiers(cfg);
    state_tables(db)?;
    db.write(|conn| {
        crate::db::spill_to(conn, &cfg.storage.dir.join("tmp"))?;
        conn.execute_batch(&format!(
            "SET memory_limit = {}; SET preserve_insertion_order = true;
             CREATE TABLE IF NOT EXISTS _state_pruned(match_id VARCHAR PRIMARY KEY, pruned_at TIMESTAMP, models_done BOOLEAN);",
            lit(&cfg.storage.memory_limit),
        ))?;
        let lots = list_lots(&riot);
        riot_views(conn, &riot, &lots)?;
        let what = match criterion {
            Criterion::Leagues => {
                guard(conn, &tiers)?;
                select(conn, &tiers)?;
                let kept_players: i64 = conn.query_row("SELECT count(*) FROM _kept", [], |r| r.get(0))?;
                println!(
                    "kept leagues: {} ({kept_players} players in riot_league)",
                    tiers.join(", ")
                );
                "without a player of these leagues".to_string()
            }
            Criterion::OlderThanDays(days) => {
                select_older(conn, days)?;
                format!("started more than {days} days ago")
            }
        };
        let total: i64 = conn.query_row("SELECT count(DISTINCT match_id) FROM riot_matches", [], |r| r.get(0))?;
        let gone: i64 = conn.query_row(
            "SELECT count(*) FROM _prune WHERE match_id IN (SELECT match_id FROM riot_matches)",
            [],
            |r| r.get(0),
        )?;
        println!(
            "games: {total}, {what}: {gone} ({:.1} %)",
            100.0 * gone as f64 / total.max(1) as f64
        );
        let touched = plan(conn, &riot, &lots)?;
        let mut by_table: BTreeMap<&str, (usize, usize, i64, u64, f64)> = BTreeMap::new();
        for t in &touched {
            let e = by_table.entry(t.table).or_default();
            e.0 += 1;
            if t.gone >= t.rows {
                e.1 += 1;
            }
            e.2 += t.gone;
            e.3 += t.bytes;
            e.4 += t.bytes as f64 * t.gone as f64 / t.rows.max(1) as f64;
        }
        let mut freed_estimate = 0.0;
        for (table, (files, removed, rows, bytes, freed)) in &by_table {
            println!(
                "  {table}: {files} files ({removed} removed), {rows} rows, {} of {} freed (estimate)",
                gb(*freed as u64),
                gb(*bytes)
            );
            freed_estimate += freed;
        }
        println!("disk freed (estimate, proportional to the rows): {}", gb(freed_estimate as u64));
        if dry_run {
            println!("dry run: nothing removed ({:.1?})", started.elapsed());
            return Ok(());
        }
        // Recorded before any file changes: an interrupted run is finished by the next one, and the games stay in
        // `_state_matches`, so the collection never fetches them again.
        conn.execute_batch(
            "INSERT OR IGNORE INTO _state_pruned SELECT match_id, now()::TIMESTAMP, false FROM _prune",
        )?;
        let before: u64 = touched.iter().map(|t| t.bytes).sum();
        let after = apply(conn, &touched)?;
        let (incremental, complete) = models(conn)?;
        println!(
            "pruned {gone} games: {} files rewritten or removed, {} freed; {incremental} incremental models cleaned, {complete} complete models to rebuild ({:.1?})",
            touched.len(),
            gb(before.saturating_sub(after)),
            started.elapsed()
        );
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flatten::Batch;
    use serde_json::json;

    fn cfg(dir: &Path, leagues: &[&str]) -> Config {
        let leagues = leagues
            .iter()
            .map(|t| format!("\"{t}\""))
            .collect::<Vec<_>>()
            .join(", ");
        toml::from_str(&format!(
            "platform = \"euw1\"\nregion = \"europe\"\n
             [collect]\nqueue = 420\nhistory_days = 30\nmax_share = 0.5\nlot_size = 100\ninterval_minutes = 30\nleagues = [{leagues}]\n
             [storage]\ndir = {:?}\nmemory_limit = \"1GB\"\n
             [serve]\naddr = \"127.0.0.1:0\"\n",
            dir.display().to_string()
        ))
        .unwrap()
    }

    /// A lot of games (`id`, players) and rank entries (`puuid`, queue, tier).
    fn lot(dir: &Path, name: &str, games: &[(&str, &[&str])], ranks: &[(&str, &str, &str)]) {
        let mut b = Batch::default();
        for (id, players) in games {
            let participants: Vec<_> = players
                .iter()
                .enumerate()
                .map(
                    |(i, p)| json!({"puuid": p, "participantId": i + 1, "teamId": 100, "kills": 1}),
                )
                .collect();
            let m = json!({"info": {"gameDuration": 1800, "participants": participants, "teams": [{"teamId": 100, "win": true}]}});
            let t = json!({"info": {"frames": [
                {"participantFrames": {"1": {"totalGold": 500}}, "events": [
                    {"type": "CHAMPION_KILL", "timestamp": 1000, "killerId": 1, "victimId": 2,
                     "victimDamageReceived": [{"basic": true, "physicalDamage": 100}]}
                ]}
            ]}});
            b.add_value("match", id, 1_796_000_000_000_000, &m).unwrap();
            b.add_value("timeline", id, 1_796_000_000_000_000, &t)
                .unwrap();
        }
        for (i, (puuid, queue, tier)) in ranks.iter().enumerate() {
            let e = json!([{"puuid": puuid, "queueType": queue, "tier": tier, "rank": "I", "leaguePoints": 10}]);
            b.add_value("league", puuid, 1_796_000_000_000_000 + i as i64, &e)
                .unwrap();
        }
        b.write(&dir.join("riot"), "2026-12-14", name).unwrap();
    }

    fn setup(name: &str) -> (PathBuf, Config, Db) {
        let dir =
            std::env::temp_dir().join(format!("pinkward-prune-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = cfg(&dir, &["MASTER", "DIAMOND"]);
        let db = Db::open(&cfg).unwrap();
        state_tables(&db).unwrap();
        // m1: a Diamond; m2: an Emerald only; m3: Master in flex only; m4: Diamond once, Emerald later.
        lot(
            &dir,
            "lot-20261214T100000000.parquet",
            &[("EUW1_1", &["a", "b"]), ("EUW1_2", &["c", "d"])],
            &[
                ("a", QUEUE_TYPE, "DIAMOND"),
                ("c", QUEUE_TYPE, "EMERALD"),
                ("e", "RANKED_FLEX_SR", "MASTER"),
                ("f", QUEUE_TYPE, "DIAMOND"),
                ("h", QUEUE_TYPE, "MASTER"),
            ],
        );
        lot(
            &dir,
            "lot-20261214T110000000.parquet",
            &[("EUW1_3", &["e", "c"])],
            &[],
        );
        lot(
            &dir,
            "lot-20261214T120000000.parquet",
            &[("EUW1_4", &["f", "g"])],
            &[("f", QUEUE_TYPE, "EMERALD")],
        );
        (dir, cfg, db)
    }

    fn files(dir: &Path) -> Vec<String> {
        list_lots(&dir.join("riot"))
    }

    fn mark_listed(db: &Db, tiers: &[&str]) {
        db.write(|c| {
            for t in tiers {
                c.execute(
                    "INSERT OR REPLACE INTO _state_leagues VALUES (?, 1, 1, 1)",
                    [t],
                )?;
            }
            Ok(())
        })
        .unwrap();
    }

    fn flat_ids(db: &Db, dir: &Path, table: &str) -> Vec<String> {
        let riot = dir.join("riot");
        db.write(|c| {
            riot_views(c, &riot, &list_lots(&riot))?;
            let mut st = c.prepare(&format!("SELECT DISTINCT match_id FROM {table} ORDER BY 1"))?;
            let rows = st.query_map([], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .unwrap()
    }

    #[test]
    fn keeps_games_with_a_player_of_the_leagues_at_any_date() {
        let (dir, cfg, db) = setup("criterion");
        mark_listed(&db, &["MASTER", "DIAMOND"]);
        // Models as the transform engine leaves them: an incremental one, a complete one, a fit.
        db.write(|c| {
            c.execute_batch(
                "CREATE TABLE _state_models(model VARCHAR PRIMARY KEY, fingerprint VARCHAR);
                 CREATE TABLE _state_lots(model VARCHAR, lot VARCHAR, PRIMARY KEY (model, lot));
                 CREATE TABLE _state_fit(model VARCHAR PRIMARY KEY, input_rows BIGINT);
                 CREATE TABLE _state_gen(model VARCHAR PRIMARY KEY, gen BIGINT, ver BIGINT);
                 CREATE TABLE inc AS SELECT pw_match_key('EUW1_' || i) AS match_key FROM range(1, 5) t(i);
                 CREATE TABLE comp AS SELECT 1 AS x;
                 CREATE TABLE fitted AS SELECT 'intercept' AS feature, 0.5 AS coefficient;
                 INSERT INTO _state_models VALUES ('inc', 'a'), ('comp', 'b'), ('fitted', 'c');
                 INSERT INTO _state_lots VALUES ('inc', 'riot_matches/date=2026-12-14/lot-20261214T100000000.parquet');
                 INSERT INTO _state_fit VALUES ('fitted', 10);
                 INSERT INTO _state_gen VALUES ('inc', 1, 3);",
            )?;
            Ok(())
        })
        .unwrap();
        let before = files(&dir);

        run(&cfg, &db, true, Criterion::Leagues).unwrap();
        assert_eq!(files(&dir), before, "a dry run changes nothing");

        run(&cfg, &db, false, Criterion::Leagues).unwrap();
        for d in DEFS.iter().filter(|d| d.seed.starts_with("match_id ")) {
            assert_eq!(
                flat_ids(&db, &dir, d.name),
                ["EUW1_1", "EUW1_4"],
                "{}",
                d.name
            );
        }
        let after = files(&dir);
        assert!(
            after.iter().all(|f| !f.contains("T110000000")),
            "a lot left empty is deleted: {after:?}"
        );
        assert!(
            after.iter().any(|f| f.starts_with("riot_league/")),
            "rank entries are kept"
        );
        assert!(
            !std::fs::read_dir(dir.join("riot/riot_events/date=2026-12-14"))
                .unwrap()
                .any(|e| e.unwrap().path().extension().is_some_and(|x| x == "tmp"))
        );
        db.read(|c| {
            let pruned: Vec<String> = c
                .prepare("SELECT match_id FROM _state_pruned ORDER BY 1")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            assert_eq!(pruned, ["EUW1_2", "EUW1_3"]);
            let models: Vec<String> = c
                .prepare("SELECT model FROM _state_models ORDER BY 1")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            assert_eq!(
                models,
                ["fitted"],
                "every model but the fit is rebuilt next pass"
            );
            let lots: i64 = c.query_row(
                "SELECT count(*) FROM _state_lots WHERE model = 'inc'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(lots, 0, "the incremental model starts again from every lot");
            let gen: (i64, i64) = c.query_row(
                "SELECT gen, ver FROM _state_gen WHERE model = 'inc'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            assert_eq!(gen, (2, 4), "the metrics reading it are computed again");
            Ok(())
        })
        .unwrap();

        // A second run finds nothing more and changes nothing, models included.
        let files_once = files(&dir);
        run(&cfg, &db, false, Criterion::Leagues).unwrap();
        assert_eq!(files(&dir), files_once);
        let gen: i64 = db
            .read(|c| {
                Ok(
                    c.query_row("SELECT gen FROM _state_gen WHERE model = 'inc'", [], |r| {
                        r.get(0)
                    })?,
                )
            })
            .unwrap();
        assert_eq!(gen, 2);
        assert_eq!(
            flat_ids(&db, &dir, "riot_participants"),
            ["EUW1_1", "EUW1_4"]
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn refuses_without_a_complete_list_of_every_league() {
        let (dir, cfg, db) = setup("guard");
        let before = files(&dir);
        // Never listed: the Diamond rows seen so far may come from a few players only.
        let e = run(&cfg, &db, false, Criterion::Leagues)
            .unwrap_err()
            .to_string();
        assert!(e.contains("pinkward leagues"), "{e}");
        // Listed, but no row of that tier on disk.
        let cfg_gm = super::tests::cfg(&dir, &["GRANDMASTER", "DIAMOND"]);
        mark_listed(&db, &["GRANDMASTER", "DIAMOND", "MASTER"]);
        let e = run(&cfg_gm, &db, false, Criterion::Leagues)
            .unwrap_err()
            .to_string();
        assert!(e.contains("no GRANDMASTER row"), "{e}");
        // No league configured: nothing says what to keep.
        let e = run(
            &super::tests::cfg(&dir, &[]),
            &db,
            false,
            Criterion::Leagues,
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("leagues is empty"), "{e}");
        assert_eq!(files(&dir), before, "nothing was touched");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Games started `days_ago` days ago, one per id, in a lot of their own.
    fn dated_lot(dir: &Path, name: &str, games: &[(&str, i64)]) {
        let mut b = Batch::default();
        let now = chrono::Utc::now().timestamp_millis();
        for (id, days_ago) in games {
            let m = json!({"info": {"gameStartTimestamp": now - days_ago * 86_400_000, "gameDuration": 1800,
                "participants": [{"puuid": "a", "participantId": 1, "teamId": 100}],
                "teams": [{"teamId": 100, "win": true}]}});
            b.add_value("match", id, 1_796_000_000_000_000, &m).unwrap();
        }
        b.write(&dir.join("riot"), "2026-12-15", name).unwrap();
    }

    #[test]
    fn retention_removes_the_old_games_once_a_week_past_it() {
        let dir =
            std::env::temp_dir().join(format!("pinkward-prune-retention-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut cfg = cfg(&dir, &[]);
        let db = Db::open(&cfg).unwrap();
        state_tables(&db).unwrap();
        dated_lot(
            &dir,
            "lot-20261215T100000000.parquet",
            &[("EUW1_1", 33), ("EUW1_2", 1)],
        );

        // Off by default, and with the oldest game only 3 days past 30, not due yet: nothing moves.
        retention(&cfg, &db).unwrap();
        cfg.storage.retention_days = 30;
        retention(&cfg, &db).unwrap();
        assert_eq!(flat_ids(&db, &dir, "riot_matches"), ["EUW1_1", "EUW1_2"]);

        dated_lot(&dir, "lot-20261215T110000000.parquet", &[("EUW1_3", 40)]);
        retention(&cfg, &db).unwrap();
        assert_eq!(flat_ids(&db, &dir, "riot_matches"), ["EUW1_2"]);
        assert!(
            files(&dir).iter().all(|f| !f.contains("T110000000")),
            "a lot left empty is deleted"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
