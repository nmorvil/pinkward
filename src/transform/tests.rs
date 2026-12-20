//! End-to-end pass tests and shared test helpers.

use super::*;
use super::{plan::Outcome, run::run_pass_report};
use crate::{config, db::Db, flatten::Batch, metrics, serve};
use duckdb::Connection;
use std::collections::BTreeMap;
use std::path::Path;

mod incremental;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name),
    )
    .unwrap()
}

fn scalar_f64(db: &Db, sql: &str) -> f64 {
    db.read(|c| Ok(c.query_row(sql, [], |r| r.get::<_, f64>(0))?))
        .unwrap()
}

fn test_cfg(dir: &Path) -> config::Config {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    config::Config {
        platform: "euw1".into(),
        region: "europe".into(),
        collect: config::Collect {
            queue: 420,
            history_days: 14,
            max_share: 0.5,
            lot_size: 100,
            interval_minutes: 30,
            concurrency: 4,
            players: vec![],
            leagues: vec![],
            crawl_per_pass: 0,
            league_refresh_hours: 24,
        },
        storage: config::Storage {
            dir: dir.to_path_buf(),
            memory_limit: "1GB".into(),
            arrival: false,
            compact_lots: 50,
            min_free_gb: 0.0,
            retention_days: 0,
        },
        serve: config::Serve {
            addr: "127.0.0.1:0".into(),
        },
        params: {
            let mut params = config::Config::load(&root.join("pinkward.toml"))
                .unwrap()
                .params;
            params.insert("percentile_min_games".to_string(), toml::Value::Integer(1));
            // ranked at every pass, so that a pass compares with a full one
            params.insert("rank_interval_minutes".to_string(), toml::Value::Integer(0));
            params
        },
    }
}

fn memory_db() -> Db {
    Db::from_connection(Connection::open_in_memory().unwrap())
}

/// The fixture timelines have no events: add a few of each kind, so that every model has something to compute.
fn with_events(timeline: &str) -> String {
    let mut v: serde_json::Value = serde_json::from_str(timeline).unwrap();
    let at = |frame: usize, ev: serde_json::Value, v: &mut serde_json::Value| {
        v["info"]["frames"][frame]["events"]
            .as_array_mut()
            .unwrap()
            .push(ev);
    };
    use serde_json::json;
    let events = [
        (
            0,
            json!({"type": "ITEM_PURCHASED", "timestamp": 5000, "participantId": 1, "itemId": 1055}),
        ),
        (
            1,
            json!({"type": "LEVEL_UP", "timestamp": 70000, "participantId": 1, "level": 2}),
        ),
        (
            1,
            json!({"type": "WARD_PLACED", "timestamp": 90000, "creatorId": 3, "wardType": "SIGHT_WARD"}),
        ),
        (
            2,
            json!({"type": "CHAMPION_KILL", "timestamp": 125000, "killerId": 1, "victimId": 6, "assistingParticipantIds": [2, 3], "position": {"x": 5000, "y": 5000}, "bounty": 300, "shutdownBounty": 0}),
        ),
        (
            2,
            json!({"type": "CHAMPION_KILL", "timestamp": 130000, "killerId": 7, "victimId": 2, "assistingParticipantIds": [8], "position": {"x": 5200, "y": 5100}, "bounty": 300, "shutdownBounty": 50}),
        ),
        (
            6,
            json!({"type": "CHAMPION_KILL", "timestamp": 400000, "killerId": 4, "victimId": 9, "position": {"x": 9000, "y": 9000}, "bounty": 300, "shutdownBounty": 0}),
        ),
        (
            8,
            json!({"type": "BUILDING_KILL", "timestamp": 500000, "killerId": 6, "teamId": 100, "assistingParticipantIds": [7], "buildingType": "TOWER_BUILDING", "towerType": "OUTER_TURRET", "laneType": "TOP_LANE", "position": {"x": 981, "y": 10441}}),
        ),
        (
            10,
            json!({"type": "ELITE_MONSTER_KILL", "timestamp": 600000, "killerId": 2, "killerTeamId": 100, "assistingParticipantIds": [1], "monsterType": "DRAGON", "monsterSubType": "FIRE_DRAGON", "position": {"x": 9866, "y": 4414}}),
        ),
    ];
    for (frame, ev) in events {
        at(frame, ev, &mut v);
    }
    v.to_string()
}

fn write_lot(dir: &Path, day: &str, name: &str, items: &[(&str, &str, &str)]) {
    let mut lot = Batch::default();
    for (kind, key, file) in items {
        let body = if *kind == "timeline" {
            with_events(&fixture(file))
        } else {
            fixture(file)
        };
        lot.add(kind, key, 1_796_000_000_000_000, &body).unwrap();
    }
    lot.write(&dir.join("riot"), day, name).unwrap();
}

/// Row count and order-independent hash of every table the pipeline builds (decimals rounded).
fn digest(db: &Db, skip: &[&str]) -> BTreeMap<String, (i64, String)> {
    db.read(|c| {
        let mut st = c.prepare(
            "SELECT table_name FROM duckdb_tables() WHERE schema_name = 'main' AND NOT temporary AND table_name NOT LIKE '\\_%' ESCAPE '\\'",
        )?;
        let names: Vec<String> = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let mut out = BTreeMap::new();
        for t in names.iter().filter(|t| !skip.iter().any(|s| t.starts_with(s))) {
            let mut st = c.prepare(&format!("SELECT column_name, column_type FROM (DESCRIBE {t})"))?;
            let cols: Vec<(String, String)> = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            // `_run` numbers the sorted runs of a table: it follows the passes, not the data
            let row = cols
                .iter()
                .filter(|(n, _)| n != "_run")
                .map(|(n, ty)| {
                    if ty == "DOUBLE" || ty == "FLOAT" {
                        format!("round(\"{n}\", 6)")
                    } else {
                        format!("\"{n}\"")
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            let v = c.query_row(
                &format!("SELECT count(*), coalesce(sum(hash(row({row}))::HUGEINT), 0)::VARCHAR FROM {t}"),
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            out.insert(t.clone(), v);
        }
        Ok(out)
    })
    .unwrap()
}

fn last_run(db: &Db, model: &str) -> String {
    db.read(|c| {
        Ok(c.query_row(
            "SELECT outcome FROM _run_stats WHERE model = ? ORDER BY run_at DESC, rowid DESC LIMIT 1",
            [model],
            |r| r.get::<_, String>(0),
        )?)
    })
    .unwrap()
}

fn pass_ok(cfg: &config::Config, db: &Db) -> Vec<(String, Outcome)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    run_pass_report(
        cfg,
        db,
        &root.join("transforms"),
        &root.join("metrics-none"),
    )
    .unwrap()
}

#[test]
fn full_pipeline_on_fixtures() {
    let tmp = std::env::temp_dir().join(format!("pinkward-it-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    // 3 matches and 2 timelines (EUW1_3 is a remake without timeline), then 2 ranks and 1 account
    let mut lot = Batch::default();
    for (kind, key, file) in [
        ("match", "EUW1_1", "match-EUW1_1.json"),
        ("match", "EUW1_2", "match-EUW1_2.json"),
        ("match", "EUW1_3", "match-EUW1_3.json"),
        ("timeline", "EUW1_1", "timeline-EUW1_1.json"),
        ("timeline", "EUW1_2", "timeline-EUW1_2.json"),
        ("league", "puuid-1", "league-puuid-1.json"),
        ("league", "puuid-6", "league-puuid-6.json"),
        ("account", "puuid-1", "account-puuid-1.json"),
    ] {
        lot.add(kind, key, 1_796_000_000_000_000, &fixture(file))
            .unwrap();
    }
    lot.write(&tmp.join("riot"), "2026-12-13", "lot-1.parquet")
        .unwrap();

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cfg = config::Config {
        platform: "euw1".into(),
        region: "europe".into(),
        collect: config::Collect {
            queue: 420,
            history_days: 14,
            max_share: 0.5,
            lot_size: 100,
            interval_minutes: 30,
            concurrency: 4,
            players: vec![],
            leagues: vec![],
            crawl_per_pass: 0,
            league_refresh_hours: 24,
        },
        storage: config::Storage {
            dir: tmp.clone(),
            memory_limit: "1GB".into(),
            arrival: false,
            compact_lots: 50,
            min_free_gb: 0.0,
            retention_days: 0,
        },
        serve: config::Serve {
            addr: "127.0.0.1:0".into(),
        },
        // The real params, so a param added to pinkward.toml needs no change here.
        params: {
            let mut params = config::Config::load(&root.join("pinkward.toml"))
                .unwrap()
                .params;
            params.insert("percentile_min_games".to_string(), toml::Value::Integer(1));
            // ranked at every pass, so that a pass compares with a full one
            params.insert("rank_interval_minutes".to_string(), toml::Value::Integer(0));
            params
        },
    };
    let db = Db::from_connection(Connection::open_in_memory().unwrap());
    run_once(&cfg, &db, &root.join("transforms"), &root.join("metrics")).unwrap();

    // A pass leaves the flat tables bound to what its models read: bind them to every lot to count them.
    let count = |t: &str| {
        db.write(|c| riot_views(c, &tmp.join("riot"), &list_lots(&tmp.join("riot"))))
            .unwrap();
        scalar_f64(&db, &format!("SELECT count(*)::DOUBLE FROM {t}"))
    };
    assert_eq!(count("stg_matches"), 3.0);
    assert_eq!(
        scalar_f64(
            &db,
            "SELECT count(*)::DOUBLE FROM stg_matches WHERE is_remake"
        ),
        1.0
    );
    assert_eq!(count("stg_participants"), 20.0);
    assert_eq!(count("stg_frames"), 2.0 * 10.0 * 16.0);
    assert_eq!(count("stg_league"), 2.0);
    assert_eq!(count("players"), 2.0);
    assert_eq!(
        scalar_f64(
            &db,
            "SELECT count(*)::DOUBLE FROM stg_matches WHERE patch = '14.24'"
        ),
        3.0
    );
    assert_eq!(
        scalar_f64(
            &db,
            "SELECT league_points::DOUBLE FROM players WHERE puuid = 'puuid-1'"
        ),
        900.0
    );
    assert_eq!(
        scalar_f64(
            &db,
            "SELECT games::DOUBLE FROM players WHERE puuid = 'puuid-1'"
        ),
        2.0
    );
    assert_eq!(
        scalar_f64(&db, "SELECT winrate FROM players WHERE puuid = 'puuid-1'"),
        0.5
    );
    let riot_id: String = db
        .read(|c| {
            Ok(c.query_row(
                "SELECT riot_id FROM players WHERE puuid = 'puuid-1'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(riot_id, "Renamed1#EUW");

    // bonus 10 then 20 gold per participant id and minute: diff -750 then -1500 for team 100
    let avg = |m: &str, p: &str| {
        scalar_f64(
            &db,
            &format!(
                "SELECT avg_value FROM metric_player WHERE metric = '{m}' AND player_id = pw_player_id('{p}')"
            ),
        )
    };
    assert_eq!(avg("gold_diff_15", "puuid-1"), -1125.0);
    assert_eq!(avg("gold_diff_15", "puuid-6"), 1125.0);
    assert_eq!(avg("cs_per_min_10", "puuid-1"), 8.0);
    assert_eq!(avg("kill_participation", "puuid-1"), 3.0 / 15.0);
    assert_eq!(
        count("metric_catalog"),
        metrics::load_catalog(&root.join("metrics"))
            .unwrap()
            .0
            .len() as f64
    );
    let pct = |p: &str| {
        scalar_f64(&db, &format!("SELECT pc.tenths[list_position((SELECT list(metric ORDER BY metric) FROM metric_catalog), 'gold_diff_15')] / 10
            FROM player_percentiles pc JOIN metric_player mp USING (player_id, role, period_days)
            WHERE mp.metric = 'gold_diff_15' AND mp.player_id = pw_player_id('{p}') ORDER BY mp.period_days LIMIT 1"))
    };
    assert!(
        pct("puuid-1") < 50.0 && pct("puuid-6") > 50.0,
        "{} {}",
        pct("puuid-1"),
        pct("puuid-6")
    );

    let players = db.read(serve::list_players).unwrap();
    assert_eq!(players.as_array().unwrap().len(), 2);
    let first = players
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["puuid"] == "puuid-1")
        .unwrap();
    assert_eq!(first["metrics"]["cs_per_min_10"]["avg"], 8.0);
    let detail = db
        .read(|c| serve::player_detail(c, "puuid-1"))
        .unwrap()
        .unwrap();
    assert_eq!(detail["recent_games"].as_array().unwrap().len(), 2);
    assert_eq!(detail["recent_games"][0]["match_id"], "EUW1_2");
    assert!(db
        .read(|c| serve::player_detail(c, "nobody"))
        .unwrap()
        .is_none());
    assert_eq!(
        db.read(serve::metric_catalog)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        metrics::load_catalog(&root.join("metrics"))
            .unwrap()
            .0
            .len()
    );
    // the catalog reaches the API in English, the language shipped (no `i18n/` folder: no translation)
    let cat = db.read(serve::metric_catalog).unwrap();
    let gd = cat
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["metric"] == "gold_diff_15")
        .unwrap();
    assert_eq!(gd["label"], "Gold diff at 15");
    assert!(gd.get("i18n").is_none(), "{gd}");
    let ratings = db.read(serve::rating_catalog).unwrap();
    let overall = ratings
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rating"] == "overall")
        .unwrap();
    assert!(!overall["label"].as_str().unwrap().is_empty());
    // the categories, in the order of metrics/categories.toml
    let categories = db.read(serve::category_catalog).unwrap();
    assert_eq!(categories[0]["id"], "lane");
    assert_eq!(categories[0]["label"], "Lane");
    let survival = categories
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "survival")
        .unwrap();
    assert_eq!(survival["label"], "Survival");

    // second pass: nothing new, nothing is duplicated
    run_once(&cfg, &db, &root.join("transforms"), &root.join("metrics")).unwrap();
    assert_eq!(count("stg_frames"), 2.0 * 10.0 * 16.0);
    assert_eq!(count("stg_participants"), 20.0);

    // a later lot holds a new rank entry: the history grows, the latest entry still wins
    let mut lot2 = Batch::default();
    lot2.add(
        "league",
        "puuid-1",
        1_796_100_000_000_000,
        &fixture("league-puuid-1.json"),
    )
    .unwrap();
    lot2.write(&tmp.join("riot"), "2026-12-14", "lot-2.parquet")
        .unwrap();
    run_once(&cfg, &db, &root.join("transforms"), &root.join("metrics")).unwrap();
    assert_eq!(count("riot_league"), 6.0);
    assert_eq!(count("stg_league"), 2.0);
    assert_eq!(count("stg_matches"), 3.0);
    assert_eq!(count("stg_frames"), 2.0 * 10.0 * 16.0);

    std::fs::remove_dir_all(&tmp).ok();
}

#[test]
fn rank_history_states_and_lp_of_a_game() {
    let tmp = std::env::temp_dir().join(format!("pinkward-lp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    // puuid-1 wins EUW1_1 (ends at 1_765_001_800 s), then loses EUW1_2 (ends at 1_765_101_500 s)
    let (end1, end2) = (1_765_001_800_i64 * 1_000_000, 1_765_101_500_i64 * 1_000_000);
    let min = 60_000_000_i64;
    let entry = |tier: &str, rank: &str, lp: i64, wins: i64, losses: i64| {
        serde_json::json!([{ "queueType": "RANKED_SOLO_5x5", "tier": tier, "rank": rank, "puuid": "puuid-1",
                 "leaguePoints": lp, "wins": wins, "losses": losses }])
        .to_string()
    };
    let mut lot = Batch::default();
    for (kind, key, file) in [
        ("match", "EUW1_1", "match-EUW1_1.json"),
        ("match", "EUW1_2", "match-EUW1_2.json"),
        ("match", "EUW1_3", "match-EUW1_3.json"),
    ] {
        lot.add(kind, key, 1_796_000_000_000_000, &fixture(file))
            .unwrap();
    }
    for (at, body) in [
        (end1 - 60 * min, entry("DIAMOND", "I", 75, 10, 5)),
        (end1 - 30 * min, entry("DIAMOND", "I", 75, 10, 5)),
        // one more game counted, EUW1_1 ended in between: promoted, +25 on the ladder
        (end1 + 10 * min, entry("MASTER", "I", 0, 11, 5)),
        // one more game counted, but EUW1_2 ended 2 minutes before: it may have been counted late, no LP
        (end2 + 2 * min, entry("DIAMOND", "I", 80, 11, 6)),
    ] {
        lot.add("league", "puuid-1", at, &body).unwrap();
    }
    lot.write(&tmp.join("riot"), "2026-12-13", "lot-1.parquet")
        .unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let db = memory_db();
    run_once(
        &test_cfg(&tmp),
        &db,
        &root.join("transforms"),
        &root.join("metrics"),
    )
    .unwrap();
    let rows = db
        .read(|c| {
            let mut st = c.prepare(
                "SELECT tier || ' ' || ladder || ' ' || (seen_until > collected_at) FROM prof_rank_history ORDER BY collected_at",
            )?;
            let r = st.query_map([], |r| r.get::<_, String>(0))?;
            Ok(r.collect::<Result<Vec<_>, _>>()?)
        })
        .unwrap();
    assert_eq!(
        rows,
        [
            "DIAMOND 2775 true",
            "MASTER 2800 false",
            "DIAMOND 2780 false"
        ]
    );
    assert_eq!(
        scalar_f64(&db, "SELECT count(*)::DOUBLE FROM prof_lp_games"),
        1.0
    );
    assert_eq!(
        scalar_f64(
            &db,
            "SELECT lp_delta::DOUBLE FROM prof_lp_games WHERE match_key = pw_match_key('EUW1_1')"
        ),
        25.0
    );
    std::fs::remove_dir_all(&tmp).ok();
}

/// A metric is computed again from scratch when its SQL changes, and only that one.
#[test]
fn a_metric_whose_sql_changed_is_rebuilt_alone() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let base = std::env::temp_dir().join(format!("pinkward-metric-sql-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (data, metrics_dir) = (base.join("data"), base.join("metrics"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&metrics_dir).unwrap();
    for f in ["gold_diff_15.sql", "cs_per_min_10.sql", "categories.toml"] {
        std::fs::copy(root.join("metrics").join(f), metrics_dir.join(f)).unwrap();
    }
    write_lot(
        &data,
        "2026-12-13",
        "lot-1.parquet",
        &[
            ("match", "EUW1_1", "match-EUW1_1.json"),
            ("timeline", "EUW1_1", "timeline-EUW1_1.json"),
        ],
    );
    let db = memory_db();
    let cfg = test_cfg(&data);
    let t = root.join("transforms");
    run_once(&cfg, &db, &t, &metrics_dir).unwrap();
    let count = |outcome: &str| {
        scalar_f64(
            &db,
            &format!("SELECT count(*)::DOUBLE FROM _run_stats WHERE model LIKE 'metric:%' AND outcome = '{outcome}'"),
        )
    };
    assert_eq!(count("full"), 2.0);
    run_once(&cfg, &db, &t, &metrics_dir).unwrap();
    assert_eq!(count("full"), 2.0, "nothing changed, nothing rebuilt");
    let path = metrics_dir.join("cs_per_min_10.sql");
    let sql = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{sql}\n-- a new comment\n")).unwrap();
    run_once(&cfg, &db, &t, &metrics_dir).unwrap();
    assert_eq!(count("full"), 3.0);
    assert_eq!(last_run(&db, "metric:cs_per_min_10"), "full");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn serve_queries_without_tables_return_empty() {
    let conn = Connection::open_in_memory().unwrap();
    assert_eq!(serve::list_players(&conn).unwrap(), serde_json::json!([]));
    assert_eq!(serve::metric_catalog(&conn).unwrap(), serde_json::json!([]));
    assert!(serve::player_detail(&conn, "x").unwrap().is_none());
}

/// A tracked player resolved twice (two lots of `riot_accounts`, a Riot ID changed in between) is one player.
#[test]
fn an_account_fetched_twice_is_one_player() {
    let base = std::env::temp_dir().join(format!("pinkward-account-twice-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let account = [("account", "puuid-1", "account-puuid-1.json")];
    write_lot(
        &base,
        "2026-12-13",
        "lot-1.parquet",
        &[("match", "EUW1_1", "match-EUW1_1.json"), account[0]],
    );
    write_lot(&base, "2026-12-14", "lot-2.parquet", &account);
    let db = memory_db();
    pass_ok(&test_cfg(&base), &db);
    assert_eq!(
        scalar_f64(
            &db,
            "SELECT count(*)::DOUBLE FROM players WHERE puuid = 'puuid-1'"
        ),
        1.0
    );
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn a_pass_after_one_that_spilled_to_disk() {
    // The second pass of `pinkward run` failed after a first pass that had spilled (`db::spill_to`).
    let dir = std::env::temp_dir().join(format!("pinkward-spill-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = test_cfg(&dir);
    let db = Db::from_connection(Connection::open(dir.join("pinkward.duckdb")).unwrap());
    db.write(|c| super::flat::setup(c, &cfg)).unwrap();
    db.write(|c| {
        c.execute_batch(
            "SET memory_limit = '128MB'; SET threads = 2;
             CREATE TABLE spilled AS SELECT i, md5(i::VARCHAR) AS h FROM range(6000000) t(i) ORDER BY h;",
        )?;
        Ok(())
    })
    .unwrap();
    let again = db.write(|c| super::flat::setup(c, &cfg));
    drop(db);
    std::fs::remove_dir_all(&dir).unwrap();
    again.unwrap();
}
