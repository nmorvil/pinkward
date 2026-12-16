//! Tests spanning the check module: synthetic projects and the fixture pipeline.

use super::*;
use crate::{config, db::Db, flatten::Batch, transform};
use duckdb::Connection;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pinkward-check-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let categories = "[[category]]\nid = \"lane\"\nlabel = \"Lane\"\n[[category]]\nid = \"combat\"\nlabel = \"Combat\"\n";
    let defaults = [("metrics/categories.toml", categories)];
    let missing = defaults
        .iter()
        .filter(|(d, _)| files.iter().all(|(p, _)| p != d));
    for (path, text) in files.iter().chain(missing) {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    dir
}

/// Problems as `file:line: message`, for a project of a few files.
fn problems(name: &str, files: &[(&str, &str)]) -> Vec<String> {
    let dir = project(name, files);
    let params: BTreeMap<String, toml::Value> =
        [("known".to_string(), toml::Value::Integer(1))].into();
    let report = check_dir(&dir, Some(&params));
    std::fs::remove_dir_all(&dir).ok();
    report.problems.iter().map(|p| p.to_string()).collect()
}

const METRIC: &str = "-- label: M\n-- direction: higher\n-- unit: gold\n-- category: lane\nSELECT player_id, match_key, role, 1.0 AS value FROM stg_participants\n";

fn assert_one(found: Vec<String>, needle: &str) {
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains(needle), "{found:#?} lacks {needle:?}");
}

#[test]
fn the_project_files_are_valid() {
    let cfg = config::Config::load(&root().join("pinkward.toml")).unwrap();
    let report = check_dir(&root(), Some(&cfg.params));
    let list: Vec<String> = report.problems.iter().map(|p| p.to_string()).collect();
    assert!(list.is_empty(), "{}", list.join("\n"));
    assert!(report.models > 20 && report.metrics > 50 && report.ratings >= 2);
}

#[test]
fn a_valid_project_has_no_problem() {
    let found = problems(
        "ok",
        &[
            ("metrics/m.sql", METRIC),
            (
                "transforms/a.sql",
                "-- unique_key: match_key\nSELECT match_key FROM stg_participants",
            ),
            ("ratings/r.toml", "[weights]\nm = 1\n[weights.top]\nm = 2\n"),
        ],
    );
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn translations_live_in_i18n() {
    let fr = "[categories]\nlane = \"Lane\"\n[metrics.m]\nlabel = \"Mé\"\n[ratings.r]\ndescription = \"d\"\n";
    let rating = ("ratings/r.toml", "[weights]\nm = 1\n");
    assert!(problems(
        "lang",
        &[("metrics/m.sql", METRIC), ("i18n/fr.toml", fr), rating]
    )
    .is_empty());
    let found = problems(
        "lang2",
        &[(
            "metrics/m.sql",
            &METRIC.replace("-- label: M", "-- label: M\n-- label.fr: Mé"),
        )],
    );
    assert_one(
        found,
        "metrics/m.sql:2: `label.fr`: translations go in i18n/<lang>.toml",
    );
    let found = problems(
        "lang3",
        &[
            ("metrics/m.sql", METRIC),
            ("i18n/fr.toml", "[metrics.n]\nlabel = \"x\"\n"),
        ],
    );
    assert_one(found, "i18n/fr.toml: unknown metric \"n\"");
    let found = problems(
        "lang4",
        &[
            ("metrics/m.sql", METRIC),
            ("i18n/fr.toml", "[metrics.m]\nlabell = \"x\"\n"),
        ],
    );
    assert_one(found, "unknown field `labell`");
}

#[test]
fn categories_come_from_their_file() {
    let draft = "[[category]]\nid = \"draft\"\nlabel = \"Draft\"\n";
    let metric = METRIC.replace("lane", "draft");
    assert!(problems(
        "cat",
        &[
            ("metrics/m.sql", &metric),
            ("metrics/categories.toml", draft)
        ]
    )
    .is_empty());
    let found = problems(
        "cat2",
        &[("metrics/m.sql", &METRIC.replace("-- category: lane\n", ""))],
    );
    assert_one(found, "`category` is required (one of lane, combat)");
}

#[test]
fn metric_headers_are_checked_with_their_line() {
    let found = problems(
        "h1",
        &[("metrics/m.sql", &METRIC.replace("direction", "directon"))],
    );
    assert_one(found, "metrics/m.sql:2: unknown header `directon`");
    let found = problems("h2", &[("metrics/m.sql", &METRIC.replace("higher", "up"))]);
    assert_one(
        found,
        "metrics/m.sql:2: `direction: up` must be one of higher, lower, none",
    );
    let found = problems(
        "h3",
        &[("metrics/m.sql", &METRIC.replace("lane", "laning"))],
    );
    assert_one(found, "metrics/m.sql:4: `category: laning` must be one of");
    // A unit is a label: any text (the interface writes a unit it does not know as it is).
    assert!(problems("h4", &[("metrics/m.sql", &METRIC.replace("gold", "wards"))]).is_empty());
    let found = problems(
        "h5",
        &[(
            "metrics/m.sql",
            &METRIC.replace("-- direction: higher", "-- featured: yes"),
        )],
    );
    assert_one(found, "metrics/m.sql:2: `featured: yes`");
    let found = problems(
        "h6",
        &[(
            "metrics/m.sql",
            &METRIC.replace("-- unit: gold", "-- label: again"),
        )],
    );
    assert_one(
        found,
        "metrics/m.sql:3: header `label` is already set on line 1",
    );
}

#[test]
fn prose_comments_are_not_headers() {
    let sql = METRIC.replace(
        "-- label: M",
        "-- Gold lead at 15: the team's, not the player's.\n-- label: M",
    );
    assert!(problems("prose", &[("metrics/m.sql", &sql)]).is_empty());
    let sql = METRIC.replace(
        "-- label: M",
        "-- Note: single word before the colon is read as a header\n-- label: M",
    );
    assert_one(
        problems("prose2", &[("metrics/m.sql", &sql)]),
        "unknown header `note`",
    );
}

#[test]
fn a_metric_must_return_its_columns() {
    let found = problems(
        "cols",
        &[(
            "metrics/m.sql",
            "-- label: M\n-- category: lane\nSELECT player_id, role, 1 AS val FROM stg_participants",
        )],
    );
    assert_one(
        found,
        "metrics/m.sql:3: the query never mentions value, match_key",
    );
    let player =
        "-- grain: player\n-- category: lane\nSELECT player_id, role, 1 AS value FROM prof_games";
    assert_one(
        problems("cols2", &[("metrics/m.sql", player)]),
        "never mentions games",
    );
}

#[test]
fn model_headers_are_checked() {
    let m = |sql: &str| problems("model", &[("transforms/a.sql", sql)]);
    assert_one(
        m("-- unique_key: nope\nSELECT match_key FROM stg_participants"),
        "transforms/a.sql:1: `unique_key: nope` is not in the query",
    );
    assert_one(
        m("-- materialized: views\nSELECT 1"),
        "transforms/a.sql:1: `materialized: views` must be table or view",
    );
    assert_one(m("-- threads: 0\nSELECT 1"), "`threads: 0`");
    assert_one(m("-- unique_key: match_key\n-- materialized: view\nSELECT match_key FROM stg_participants"), "a view cannot be incremental");
    assert_one(
        m("-- target: win\nSELECT 1 AS win"),
        "`target` only applies with `-- fit: logistic`",
    );
    assert_one(m("-- fit: logistic\nSELECT 1 AS win"), "needs a -- target");
    assert_one(
        m("-- fit: logistic\n-- target: loss\nSELECT 1 AS win"),
        "`target: loss` is not in the query",
    );
    assert_one(
        m("-- fit: ridge\n-- target: win\nSELECT 1 AS win"),
        "not supported",
    );
    assert_one(
        m("SELECT * FROM riot_nothing"),
        "unknown flat table `riot_nothing`",
    );
    assert_one(
        m("SELECT getvariable('unknown_param')"),
        "transforms/a.sql:1: `getvariable('unknown_param')`",
    );
    assert!(
        m("SELECT getvariable('known'), getvariable('pw_now'), riot_id FROM riot_matches")
            .is_empty()
    );
    assert_one(
        problems("model2", &[("transforms/riot_x.sql", "SELECT 1")]),
        "a table the engine writes itself",
    );
    assert_one(
        problems("model3", &[("transforms/metric_values.sql", "SELECT 1")]),
        "a table the engine writes itself",
    );
}

#[test]
fn duplicates_and_cycles_are_found() {
    let found = problems(
        "dup",
        &[
            ("transforms/a/x.sql", "SELECT 1"),
            ("transforms/b/X.sql", "SELECT 2"),
        ],
    );
    assert_one(found, "two transforms are named");
    let found = problems(
        "cycle",
        &[
            ("transforms/a.sql", "SELECT *\nFROM b"),
            ("transforms/b.sql", "SELECT * FROM c"),
            ("transforms/c.sql", "SELECT * FROM a"),
        ],
    );
    assert_one(
        found,
        "transforms/a.sql:2: dependency cycle: a -> b -> c -> a",
    );
}

#[test]
fn a_metrics_subfolder_is_reported() {
    let found = problems("sub", &[("metrics/old/m.sql", METRIC)]);
    assert_one(
        found,
        "metrics/old: metrics are read from the top of metrics/ only",
    );
}

#[test]
fn ratings_are_checked() {
    let files = |rating: &str| {
        vec![
            ("metrics/m.sql", METRIC.to_string()),
            ("metrics/n.sql", METRIC.replace("higher", "none")),
            ("ratings/r.toml", rating.to_string()),
        ]
    };
    let run = |name: &str, rating: &str| {
        let f = files(rating);
        let refs: Vec<(&str, &str)> = f.iter().map(|(a, b)| (*a, b.as_str())).collect();
        problems(name, &refs)
    };
    assert_one(
        run("r1", "label = \"R\"\n\n[weights]\nm = 1\nzzz = 2\n"),
        "ratings/r.toml:5: unknown metric `zzz`",
    );
    assert_one(
        run("r2", "[weights]\nm = 1\n\n[weights.JUNGLE]\nzzz = 2\n"),
        "ratings/r.toml:5: unknown metric `zzz`",
    );
    assert_one(
        run("r3", "[weights]\nm = 1\nn = 1\n"),
        "ratings/r.toml:3: metric `n` has `direction: none`",
    );
    assert_one(
        run("r4", "[weights]\nm = 1\n[weights.MID]\nm = 2\n"),
        "ratings/r.toml:3: unknown role `MID`",
    );
    assert_one(run("r5", "[weights]\nm = -1\n"), "0 or more");
    assert_one(run("r6", "[weights]\nm = 0\n"), "every weight is 0");
    assert_one(
        run("r7", "[weights\nm = 1\n"),
        "ratings/r.toml:1: not valid TOML",
    );
}

// Tests per metric: `tests/metrics.toml` lists, per metric, the average value the pipeline gives a player of
// the fixtures (the fake games of `tests/fixtures`, built by `generate.py`). Add a `[[expect]]` for your metric.

#[derive(serde::Deserialize)]
struct Expectations {
    expect: Vec<Expect>,
}

#[derive(serde::Deserialize)]
struct Expect {
    metric: String,
    player: String,
    role: Option<String>,
    avg: f64,
    why: Option<String>,
}

fn fixture(name: &str) -> String {
    std::fs::read_to_string(root().join("tests/fixtures").join(name)).unwrap()
}

#[test]
fn metrics_give_the_expected_values_on_the_fixtures() {
    let tmp = std::env::temp_dir().join(format!("pinkward-expect-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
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

    let mut cfg = config::Config::load(&root().join("pinkward.toml")).unwrap();
    cfg.storage.dir = tmp.clone();
    cfg.storage.arrival = false;
    cfg.params
        .insert("percentile_min_games".to_string(), toml::Value::Integer(1));
    let db = Db::from_connection(Connection::open_in_memory().unwrap());
    transform::run_once(
        &cfg,
        &db,
        &root().join("transforms"),
        &root().join("metrics"),
    )
    .unwrap();

    let text = std::fs::read_to_string(root().join("tests/metrics.toml")).unwrap();
    let expectations: Expectations = toml::from_str(&text).unwrap();
    assert!(expectations.expect.len() >= 5);
    let mut wrong = vec![];
    for e in &expectations.expect {
        let role = e
            .role
            .as_deref()
            .map_or(String::new(), |r| format!("AND role = '{r}'"));
        let got: Option<f64> = db
            .with(|c| {
                Ok(c.query_row(
                    &format!(
                        "SELECT avg(avg_value) FROM metric_player WHERE metric = '{}' AND player_id = pw_player_id('{}') {role}",
                        e.metric, e.player
                    ),
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        if !got.is_some_and(|g| (g - e.avg).abs() < 1e-9) {
            wrong.push(format!(
                "{} for {}: expected {}, got {got:?}{}",
                e.metric,
                e.player,
                e.avg,
                e.why.as_ref().map_or(String::new(), |w| format!(" ({w})"))
            ));
        }
    }
    std::fs::remove_dir_all(&tmp).ok();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_model_that_keeps_some_values_refuses_a_reader_asking_for_another() {
    let model = "-- unique_key: match_key\n-- keeps: minute in lane_minutes\nSELECT match_key, minute FROM stg_participants WHERE list_contains(getvariable('lane_minutes'), minute)";
    let view = "-- materialized: view\nSELECT * FROM lm";
    let at = |m: u32| {
        METRIC.replace(
            "FROM stg_participants",
            &format!("FROM lm_view WHERE minute IN (10, {m})"),
        )
    };
    let check = |metric: &str, list: Option<Vec<i64>>| {
        let dir = project(
            &format!("keeps-{}", metric.len()),
            &[
                ("transforms/lm.sql", model),
                ("transforms/lm_view.sql", view),
                ("metrics/m.sql", metric),
            ],
        );
        let mut params: BTreeMap<String, toml::Value> = BTreeMap::new();
        if let Some(list) = list {
            params.insert(
                "lane_minutes".into(),
                toml::Value::Array(list.into_iter().map(toml::Value::Integer).collect()),
            );
        }
        let found: Vec<String> = check_dir(&dir, Some(&params))
            .problems
            .iter()
            .map(|p| p.to_string())
            .collect();
        std::fs::remove_dir_all(&dir).ok();
        found
    };
    assert!(check(&at(15), Some(vec![5, 10, 15])).is_empty());
    assert_one(
        check(&at(20), Some(vec![5, 10, 15])),
        "metrics/m.sql:5: reads minute 20 of `lm`, which keeps only minute [5, 10, 15] (`lane_minutes` in [params] of pinkward.toml): add 20 there",
    );
    let missing = check(&at(15), None);
    assert!(
        missing
            .iter()
            .any(|p| p.contains("needs `lane_minutes = [...]`")),
        "{missing:#?}"
    );
}
