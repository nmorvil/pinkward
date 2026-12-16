//! Incremental, chain and compaction pass tests.

use super::*;
use crate::transform::{plan::Outcome, run::run_pass_report};

#[test]
fn incremental_passes_give_the_same_tables_as_one_full_pass() {
    incremental_equals_full(false);
}

#[test]
fn incremental_passes_with_arrival_numbers_give_the_same_tables() {
    incremental_equals_full(true);
}

fn incremental_equals_full(arrival: bool) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let base = std::env::temp_dir().join(format!("pinkward-incr-{arrival}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (one, two) = (base.join("one"), base.join("two"));
    std::fs::create_dir_all(&one).unwrap();
    let first: &[(&str, &str, &str)] = &[
        ("match", "EUW1_1", "match-EUW1_1.json"),
        ("timeline", "EUW1_1", "timeline-EUW1_1.json"),
        ("league", "puuid-1", "league-puuid-1.json"),
        ("account", "puuid-1", "account-puuid-1.json"),
    ];
    let second: &[(&str, &str, &str)] = &[
        ("match", "EUW1_2", "match-EUW1_2.json"),
        ("match", "EUW1_3", "match-EUW1_3.json"),
        ("timeline", "EUW1_2", "timeline-EUW1_2.json"),
    ];
    write_lot(&one, "2026-12-13", "lot-1.parquet", first);

    let db = memory_db();
    let mut cfg = test_cfg(&one);
    cfg.storage.arrival = arrival;
    let (t, m) = (root.join("transforms"), root.join("metrics"));
    run_once(&cfg, &db, &t, &m).unwrap();
    write_lot(&one, "2026-12-14", "lot-2.parquet", second);
    let report = run_pass_report(&cfg, &db, &t, &m).unwrap();
    let outcome = |n: &str| report.iter().find(|(m, _)| m == n).unwrap().1.clone();
    // the second pass only computes the rows of the new lot, all the way down
    for n in [
        "stg_matches",
        "stg_participants",
        "stg_kills",
        "lane_minute",
        "fight_player_game",
        "wp_player_game",
    ] {
        assert!(
            matches!(outcome(n), Outcome::Appended(_)),
            "{n}: {:?}",
            outcome(n)
        );
    }
    // the models keyed by player compute the players of the new lot again
    for n in ["players", "prof_main_role", "prof_sessions", "prof_games"] {
        assert!(
            matches!(outcome(n), Outcome::Appended(_)),
            "{n}: {:?}",
            outcome(n)
        );
    }
    // event and minute grain models are views: nothing to write
    for n in [
        "stg_events",
        "stg_frames",
        "fight_kills",
        "fights",
        "lane_minute_diff",
        "wp_states",
        "wp_credit",
    ] {
        assert_eq!(outcome(n), Outcome::View, "{n}");
    }
    let before = digest(&db, &[]);

    // nothing new: nothing moves
    let report = run_pass_report(&cfg, &db, &t, &m).unwrap();
    for (n, o) in &report {
        assert!(
            !matches!(o, Outcome::Full | Outcome::Appended(_)),
            "{n}: {o:?}"
        );
    }
    assert_eq!(digest(&db, &[]), before);
    // ... and the metrics and the ratings are not even looked at
    assert_eq!(last_run(&db, "metrics"), "skipped");
    assert_eq!(last_run(&db, "ratings"), "skipped");

    // the same lots read in one pass
    write_lot(&one, "2026-12-13", "lot-1.parquet", first);
    std::fs::create_dir_all(&two).unwrap();
    write_lot(&two, "2026-12-13", "lot-1.parquet", first);
    write_lot(&two, "2026-12-14", "lot-2.parquet", second);
    let fresh = memory_db();
    run_once(&test_cfg(&two), &fresh, &t, &m).unwrap();
    // the fit and what the metrics rank depend on the order rows come in: only their sizes are compared
    let skip = [
        "wp_model",
        "metric_values",
        "metric_profile",
        "metric_player",
    ];
    assert_eq!(digest(&db, &skip), digest(&fresh, &skip));
    let rows = |db: &Db, t: &str| scalar_f64(db, &format!("SELECT count(*)::DOUBLE FROM {t}"));
    for t in [
        "metric_values",
        "metric_profile",
        "metric_player",
        "wp_model",
    ] {
        assert_eq!(rows(&db, t), rows(&fresh, t), "{t}");
    }
    assert!(rows(&db, "stg_kills") > 0.0);
    // metrics that only read per-game tables ran on the new games only, and give what one pass gives
    let appended = scalar_f64(&db, "SELECT coalesce(max(rows), 0)::DOUBLE FROM _run_stats WHERE model = 'metrics:new_games' AND outcome = 'appended'");
    assert!(appended > 10.0, "{appended}");
    let same = |q: &str| {
        let one = |d: &Db| {
            d.read(|c| Ok(c.query_row(q, [], |r| r.get::<_, String>(0))?))
                .unwrap()
        };
        assert_eq!(one(&db), one(&fresh), "{q}");
    };
    same("SELECT count(*) || '/' || coalesce(sum(hash(row(metric, player_id, match_key, role, round(value, 6)))::HUGEINT), 0) FROM metric_values WHERE metric NOT LIKE 'wp\\_%' ESCAPE '\\'");
    same("SELECT count(*)::VARCHAR FROM player_games");
    // the averages are computed again for the players of the new games only
    same("SELECT count(*) || '/' || coalesce(sum(hash(row(metric, player_id, role, period_days, games, round(avg_value, 6), round(stddev, 6)))::HUGEINT), 0) FROM metric_player WHERE metric NOT LIKE 'wp\\_%' ESCAPE '\\'");
    // ... and everything ranked from them (the win probability metrics follow a fit that is not refitted on a lot)
    same("SELECT count(*) || '/' || coalesce(sum(hash(row(metric, role, period_days, round(score, 6), below, equal, total))::HUGEINT), 0) FROM metric_reference WHERE metric NOT LIKE 'wp\\_%' ESCAPE '\\'");
    same("SELECT count(*) || '/' || coalesce(sum(hash(row(pc.player_id, pc.role, pc.period_days, n.metric, pc.tenths[n.pos]))::HUGEINT), 0)
          FROM player_percentiles pc, (SELECT metric, row_number() OVER (ORDER BY metric) AS pos FROM metric_catalog) n
          WHERE n.metric NOT LIKE 'wp\\_%' ESCAPE '\\'");
    same("SELECT count(*) || '/' || coalesce(sum(hash(row(player_id, period_days, games, round(winrate, 6), main_role))::HUGEINT), 0) FROM player_period");
    std::fs::remove_dir_all(&base).ok();
}

/// With `rank_interval_minutes`, a pass within the interval computes the averages of its games and the players'
/// rows of the list, and keeps the last ranking; the first pass once it is over ranks, even with nothing new, and
/// gives what one full pass gives.
#[test]
fn the_players_are_ranked_again_once_the_interval_is_over() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let base = std::env::temp_dir().join(format!("pinkward-rank-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (one, two) = (base.join("one"), base.join("two"));
    std::fs::create_dir_all(&one).unwrap();
    std::fs::create_dir_all(&two).unwrap();
    let first: &[(&str, &str, &str)] = &[
        ("match", "EUW1_1", "match-EUW1_1.json"),
        ("timeline", "EUW1_1", "timeline-EUW1_1.json"),
        ("league", "puuid-1", "league-puuid-1.json"),
        ("account", "puuid-1", "account-puuid-1.json"),
    ];
    let second: &[(&str, &str, &str)] = &[
        ("match", "EUW1_2", "match-EUW1_2.json"),
        ("match", "EUW1_3", "match-EUW1_3.json"),
        ("timeline", "EUW1_2", "timeline-EUW1_2.json"),
    ];
    let (t, m) = (root.join("transforms"), root.join("metrics"));
    let db = memory_db();
    let mut cfg = test_cfg(&one);
    cfg.storage.arrival = true;
    cfg.params.insert(
        "rank_interval_minutes".to_string(),
        toml::Value::Integer(60),
    );
    let rankings = || {
        scalar_f64(
            &db,
            "SELECT count(*)::DOUBLE FROM _run_stats WHERE model = 'ranking'",
        )
    };
    let ranked = [
        "metric_reference",
        "player_percentiles",
        "player_champion_percentiles",
        "player_rating",
    ];
    let tables = |names: &[&str]| -> Vec<(String, (i64, String))> {
        digest(&db, &[])
            .into_iter()
            .filter(|(t, _)| names.contains(&t.as_str()))
            .collect()
    };

    write_lot(&one, "2026-12-13", "lot-1.parquet", first);
    run_once(&cfg, &db, &t, &m).unwrap();
    assert_eq!(rankings(), 1.0, "the first pass ranks");
    let last_ranking = tables(&ranked);
    let averages = tables(&["metric_player"]);

    // within the interval: the averages move, the ranking does not
    write_lot(&one, "2026-12-14", "lot-2.parquet", second);
    run_once(&cfg, &db, &t, &m).unwrap();
    assert_eq!(rankings(), 1.0);
    assert_eq!(tables(&ranked), last_ranking);
    assert_ne!(tables(&["metric_player"]), averages);
    assert_eq!(last_run(&db, "ratings"), "appended");
    // ... but every player of the period is in the list, with their games of now
    let stale = scalar_f64(
        &db,
        "SELECT count(*)::DOUBLE FROM (SELECT pp.* FROM player_period pp SEMI JOIN players USING (player_id)) pp
         FULL JOIN player_list l USING (player_id, period_days)
         WHERE l.games IS DISTINCT FROM pp.games OR l.main_role IS DISTINCT FROM pp.main_role",
    );
    assert_eq!(stale, 0.0);
    let page = db
        .read(|c| crate::serve::players_page(c, &Default::default()))
        .unwrap();
    assert!(page["total"].as_i64().unwrap() > 0, "{page}");

    // nothing new, the interval not over: nothing to do
    run_once(&cfg, &db, &t, &m).unwrap();
    assert_eq!(last_run(&db, "metrics"), "skipped");
    assert_eq!(rankings(), 1.0);

    // an hour later, with nothing new: the averages of the last pass are ranked
    db.write(|c| {
        Ok(c.execute_batch(
            "UPDATE _state_metrics SET value = (value::BIGINT - 3600000000)::VARCHAR WHERE key = 'rank_now'",
        )?)
    })
    .unwrap();
    run_once(&cfg, &db, &t, &m).unwrap();
    assert_eq!(rankings(), 2.0);
    assert_eq!(last_run(&db, "ratings"), "full");
    // ... and once ranked, nothing is pending
    run_once(&cfg, &db, &t, &m).unwrap();
    assert_eq!(rankings(), 2.0);

    // the same lots in one pass
    write_lot(&two, "2026-12-13", "lot-1.parquet", first);
    write_lot(&two, "2026-12-14", "lot-2.parquet", second);
    let fresh = memory_db();
    let mut full = test_cfg(&two);
    full.storage.arrival = true;
    run_once(&full, &fresh, &t, &m).unwrap();
    // the fit and what the metrics rank depend on the order rows come in (see `incremental_equals_full`)
    let skip = [
        "wp_model",
        "metric_values",
        "metric_profile",
        "metric_player",
    ];
    assert_eq!(digest(&db, &skip), digest(&fresh, &skip));
    std::fs::remove_dir_all(&base).ok();
}

/// A chain of models with random values: a row that is not recomputed keeps its value.
#[test]
fn a_new_lot_only_computes_its_own_rows_through_views_and_tables() {
    chain(false);
}

#[test]
fn a_new_lot_only_computes_its_own_rows_with_arrival_numbers() {
    chain(true);
}

fn chain(arrival: bool) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let base =
        std::env::temp_dir().join(format!("pinkward-chain-{arrival}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let models = base.join("models");
    std::fs::create_dir_all(&models).unwrap();
    for (name, sql) in [
        ("players", "SELECT 'x' AS puuid, 0::BIGINT AS player_id WHERE false"),
        ("a", "-- unique_key: match_id\nSELECT match_id, random() AS r FROM riot_matches"),
        ("b", "-- unique_key: match_id\nSELECT match_id, r, random() AS r2 FROM a"),
        ("c", "-- materialized: view\nSELECT match_id, r2 FROM b"),
        ("d", "-- unique_key: match_id\nSELECT c.match_id, c.r2 + a.r AS s FROM c JOIN a USING (match_id)"),
        ("e", "SELECT count(*) AS n FROM d"),
        ("f", "-- unique_key: match_id\nSELECT a.match_id, e.n FROM a, e"),
    ] {
        std::fs::write(models.join(format!("{name}.sql")), sql).unwrap();
    }
    let dir = base.join("data");
    std::fs::create_dir_all(&dir).unwrap();
    write_lot(
        &dir,
        "2026-12-13",
        "lot-1.parquet",
        &[("match", "EUW1_1", "match-EUW1_1.json")],
    );
    let db = memory_db();
    let mut cfg = test_cfg(&dir);
    cfg.storage.arrival = arrival;
    let metrics = root.join("metrics-none");
    let first = run_pass_report(&cfg, &db, &models, &metrics).unwrap();
    assert!(first
        .iter()
        .all(|(_, o)| matches!(o, Outcome::Full | Outcome::View)));
    let get = |sql: &str| scalar_f64(&db, sql);
    let (r, r2, s) = (
        get("SELECT r FROM a WHERE match_id = 'EUW1_1'"),
        get("SELECT r2 FROM b WHERE match_id = 'EUW1_1'"),
        get("SELECT s FROM d WHERE match_id = 'EUW1_1'"),
    );
    assert_eq!(get("SELECT n::DOUBLE FROM f"), 1.0);

    write_lot(
        &dir,
        "2026-12-14",
        "lot-2.parquet",
        &[("match", "EUW1_2", "match-EUW1_2.json")],
    );
    let report = run_pass_report(&cfg, &db, &models, &metrics).unwrap();
    let outcome = |n: &str| report.iter().find(|(m, _)| m == n).unwrap().1.clone();
    for n in ["a", "b", "d"] {
        assert_eq!(outcome(n), Outcome::Appended(1), "{n}");
    }
    // `e` counts every row of `d`, so `f`, which reads it, is rebuilt in full
    assert_eq!(outcome("e"), Outcome::Full);
    assert_eq!(outcome("f"), Outcome::Full);
    // old rows were not computed again (they would have drawn new random numbers)...
    assert_eq!(get("SELECT r FROM a WHERE match_id = 'EUW1_1'"), r);
    assert_eq!(get("SELECT r2 FROM b WHERE match_id = 'EUW1_1'"), r2);
    assert_eq!(get("SELECT s FROM d WHERE match_id = 'EUW1_1'"), s);
    // ...and the new ones were computed from the new rows of the tables upstream, not from random numbers of their own
    assert_eq!(get("SELECT count(*)::DOUBLE FROM a"), 2.0);
    assert_eq!(
        get("SELECT count(*)::DOUBLE FROM b JOIN a USING (match_id) WHERE a.r = b.r"),
        2.0
    );
    assert_eq!(
        get("SELECT count(*)::DOUBLE FROM d JOIN b USING (match_id) JOIN a USING (match_id) WHERE d.s = b.r2 + a.r"),
        2.0
    );
    assert_eq!(get("SELECT min(n)::DOUBLE FROM f"), 2.0);
    // no temporary object hides a table once the pass is over (with arrival numbers, a view only hides the column)
    assert_eq!(
        get("SELECT count(*)::DOUBLE FROM duckdb_views() WHERE temporary AND view_name IN ('a', 'b', 'd')"),
        if arrival { 3.0 } else { 0.0 }
    );
    if arrival {
        // in arrival order, and numbered by the lot the key came in
        assert_eq!(
            get("SELECT count(DISTINCT _arrival)::DOUBLE FROM memory.main.a"),
            2.0
        );
    }
    let third = run_pass_report(&cfg, &db, &models, &metrics).unwrap();
    assert!(third
        .iter()
        .all(|(_, o)| matches!(o, Outcome::Skipped | Outcome::View)));
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn compacted_lots_give_the_same_tables_and_keep_the_state() {
    let base = std::env::temp_dir().join(format!("pinkward-compact-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    type Item<'a> = (&'a str, &'a str, &'a str);
    let lots: [(&str, &str, &[Item]); 3] = [
        (
            "lot-20261213T100000000.parquet",
            "2026-12-13",
            &[
                ("match", "EUW1_1", "match-EUW1_1.json"),
                ("timeline", "EUW1_1", "timeline-EUW1_1.json"),
                ("league", "puuid-1", "league-puuid-1.json"),
            ],
        ),
        (
            "lot-20261213T110000000.parquet",
            "2026-12-13",
            &[
                ("match", "EUW1_2", "match-EUW1_2.json"),
                ("timeline", "EUW1_2", "timeline-EUW1_2.json"),
            ],
        ),
        (
            "lot-20261214T090000000.parquet",
            "2026-12-14",
            &[("match", "EUW1_3", "match-EUW1_3.json")],
        ),
    ];
    for (name, day, items) in lots {
        write_lot(&base, day, name, items);
    }
    let db = memory_db();
    let mut cfg = test_cfg(&base);
    cfg.storage.arrival = true;
    pass_ok(&cfg, &db);
    let before = digest(&db, &[]);
    let files = |t: &str| {
        let mut v: Vec<String> = list_lots(&base.join("riot"))
            .into_iter()
            .filter(|l| l.starts_with(&format!("{t}/")))
            .collect();
        v.sort();
        v
    };
    assert_eq!(files("riot_matches").len(), 3);

    crate::storage::compact(&cfg, &db, 2).unwrap();
    assert_eq!(
        files("riot_matches"),
        [
            "riot_matches/date=2026-12-13/lot-20261213T100000000+20261213T110000000.parquet",
            "riot_matches/date=2026-12-14/lot-20261214T090000000.parquet"
        ]
    );
    // the league table has only one lot: nothing to merge
    assert_eq!(files("riot_league").len(), 1);

    // nothing is computed again, nothing changes
    let report = pass_ok(&cfg, &db);
    for (n, o) in &report {
        assert!(!matches!(o, Outcome::Appended(_)), "{n}: {o:?}");
    }
    assert!(report.iter().any(|(_, o)| *o == Outcome::Skipped));
    assert_eq!(digest(&db, &[]), before);

    // a lot arriving later is the only one computed
    write_lot(
        &base,
        "2026-12-14",
        "lot-20261214T100000000.parquet",
        &[("match", "EUW1_2", "match-EUW1_2.json")],
    );
    let report = pass_ok(&cfg, &db);
    let outcome = |n: &str| report.iter().find(|(m, _)| m == n).unwrap().1.clone();
    assert_eq!(outcome("stg_matches"), Outcome::Appended(1));

    // a model that had computed only one of two lots blocks the merge
    let db2 = memory_db();
    let base2 = base.join("two");
    std::fs::create_dir_all(&base2).unwrap();
    write_lot(
        &base2,
        "2026-12-13",
        "lot-20261213T100000000.parquet",
        lots[0].2,
    );
    let cfg2 = test_cfg(&base2);
    pass_ok(&cfg2, &db2);
    write_lot(
        &base2,
        "2026-12-13",
        "lot-20261213T110000000.parquet",
        lots[1].2,
    );
    crate::storage::compact(&cfg2, &db2, 2).unwrap();
    assert_eq!(
        list_lots(&base2.join("riot"))
            .iter()
            .filter(|l| l.starts_with("riot_matches/"))
            .count(),
        2
    );
    std::fs::remove_dir_all(&base).ok();
}
