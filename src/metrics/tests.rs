//! Tests of the metrics module: headers, translations, stages, aggregation, percentiles and run history.

use std::collections::BTreeSet;
use std::path::Path;

use super::fixture::*;
use super::model::{computed_sql, translate};
use super::sql::{periods, DEFAULT_PERIODS};
use super::*;
use crate::db::Db;

#[test]
fn reads_header() {
    let m = parse_metric(
        "gold",
        "-- label: Écart d'or\n-- short: ÉO@15\n-- description: Or: moins l'autre\n-- direction: lower\n-- unit: or\n-- featured: true\nSELECT 1",
    )
    .unwrap();
    assert_eq!(m.label, "Écart d'or");
    assert_eq!(m.short, "ÉO@15");
    // without `short`, the label
    assert_eq!(
        parse_metric("x", "-- label: Gold\nSELECT 1").unwrap().short,
        "Gold"
    );
    assert_eq!(parse_metric("x", "SELECT 1").unwrap().short, "x");
    assert_eq!(m.description, "Or: moins l'autre");
    assert_eq!(m.direction, Direction::Lower);
    assert!(m.featured);
    assert_eq!(m.unit, "or");
}

#[test]
fn header_direction() {
    let dir = |h: &str| parse_metric("x", &format!("{h}\nSELECT 1")).map(|m| m.direction);
    assert_eq!(dir("-- direction: none").unwrap(), Direction::None);
    assert_eq!(dir("-- direction: Higher").unwrap(), Direction::Higher);
    // the former header is still read, `direction` wins when both are there
    assert_eq!(dir("-- higher_is_better: false").unwrap(), Direction::Lower);
    assert_eq!(dir("-- higher_is_better: true").unwrap(), Direction::Higher);
    assert_eq!(
        dir("-- higher_is_better: false\n-- direction: none").unwrap(),
        Direction::None
    );
    assert!(dir("-- direction: up").is_err());
    assert!(dir("-- higher_is_better: maybe").is_err());
    assert!(dir("-- featured: yes").is_err());
}

#[test]
fn every_metric_file_declares_its_direction() {
    let (metrics, _, _) = load_catalog(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("metrics")
            .as_path(),
    )
    .unwrap();
    assert!(metrics.len() > 70);
    let none: Vec<_> = metrics
        .iter()
        .filter(|m| m.direction == Direction::None)
        .map(|m| m.name.as_str())
        .collect();
    assert!(none.contains(&"prof_pool_size") && none.contains(&"lane_first_back"));
    assert!(metrics.iter().filter(|m| m.featured).count() >= 8);
    for m in &metrics {
        assert!(
            !(m.featured && m.direction == Direction::None),
            "{} is featured but has no direction",
            m.name
        );
        assert!(!m.sql.contains("higher_is_better"), "{}", m.name);
        // every shipped metric is in French, with texts of its own
        let fr = m
            .i18n
            .get("fr")
            .unwrap_or_else(|| panic!("{} has no French texts", m.name));
        assert!(
            [&fr.label, &fr.short, &fr.description]
                .iter()
                .all(|t| !t.is_empty()),
            "{}",
            m.name
        );
        assert_ne!(
            fr.description, m.description,
            "{} is not translated",
            m.name
        );
    }
}

#[test]
fn translations_fall_back_to_the_default_text() {
    let langs: crate::texts::Translations = [
        (
            "fr".to_string(),
            toml::from_str("[metrics.x]\nlabel = \"Or\"\n[metrics.y]\nlabel = \"Or\"\n").unwrap(),
        ),
        (
            "pt-br".to_string(),
            toml::from_str("[metrics.x]\nshort = \"OU\"\n").unwrap(),
        ),
    ]
    .into();
    let m = parse_metric(
        "x",
        "-- label: Gold\n-- short: GD\n-- description: Gold diff\nSELECT 1",
    )
    .unwrap();
    let tr = translate(&m, &langs);
    let fr = &tr["fr"];
    assert_eq!(
        (
            fr.label.as_str(),
            fr.short.as_str(),
            fr.description.as_str()
        ),
        ("Or", "GD", "Gold diff")
    );
    assert_eq!(tr["pt-br"].short, "OU");
    // no short of its own: the translated label stands in
    let m = parse_metric("y", "-- label: Gold\nSELECT 1").unwrap();
    assert_eq!(translate(&m, &langs)["fr"].short, "Or");
    let m = parse_metric("z", "-- label: Gold\nSELECT 1").unwrap();
    assert!(translate(&m, &langs).is_empty());
    // a translation in a header is refused: it has one place, i18n/
    assert!(parse_metric("w", "-- label: Gold\n-- label.fr: Or\nSELECT 1").is_err());
    // the texts alone do not change what a metric computes
    assert_eq!(
        computed_sql("-- label: A\n-- unit: x\nSELECT 1"),
        computed_sql("-- label: C\n-- unit: x\nSELECT 1")
    );
}

#[test]
fn header_defaults_and_errors() {
    let m = parse_metric("x", "SELECT 1").unwrap();
    assert_eq!(
        (m.label.as_str(), m.direction, m.unit.as_str(), m.featured),
        ("x", Direction::Higher, "", false)
    );
}

#[test]
fn header_category_and_grain() {
    let m = parse_metric("x", "-- category: Profile\n-- grain: player\nSELECT 1").unwrap();
    assert_eq!((m.category.as_str(), m.grain), ("profile", Grain::Player));
    let d = parse_metric("x", "SELECT 1").unwrap();
    // the category is checked against metrics/categories.toml when the catalog is loaded, not here
    assert_eq!((d.category.as_str(), d.grain), ("", Grain::Match));
    assert!(parse_metric("x", "-- grain: team\nSELECT 1").is_err());
}

fn get(db: &Db, sql: &str) -> f64 {
    db.with(|c| Ok(c.query_row(sql, [], |r| r.get::<_, f64>(0))?))
        .unwrap()
}

fn pct(db: &Db, metric: &str, puuid: &str, period: u32) -> f64 {
    get(db, &format!("SELECT tenths[list_position((SELECT list(metric ORDER BY metric) FROM metric_catalog), '{metric}')] / 10 FROM player_percentiles WHERE player_id = pw_player_id('{puuid}') AND period_days = {period}"))
}

#[test]
fn percentiles_by_period() {
    let db = db();
    // 7 days: a (avg 23.3 over 3 games) and b (avg 2 over 2) only
    assert_eq!(get(&db, "SELECT avg_value FROM metric_player WHERE metric = 'm' AND player_id = pw_player_id('a') AND period_days = 7").round(), 23.0);
    assert_eq!(get(&db, "SELECT games::DOUBLE FROM metric_player WHERE metric = 'm' AND player_id = pw_player_id('b') AND period_days = 7"), 2.0);
    assert_eq!(pct(&db, "m", "a", 7), 75.0);
    assert_eq!(pct(&db, "m", "b", 7), 25.0);
    // c only played 15+ days ago: no row in 7 days, one in 30
    assert_eq!(
        get(
            &db,
            "SELECT count(*)::DOUBLE FROM metric_player WHERE player_id = pw_player_id('c') AND period_days = 7"
        ),
        0.0
    );
    assert_eq!(
        get(
            &db,
            "SELECT count(*)::DOUBLE FROM player_period WHERE player_id = pw_player_id('c') AND period_days = 7"
        ),
        0.0
    );
    assert_eq!(
        get(
            &db,
            "SELECT games::DOUBLE FROM player_period WHERE player_id = pw_player_id('c') AND period_days = 30"
        ),
        2.0
    );
    // the longest period is the whole history: b's old 100 counts there only
    assert_eq!(pct(&db, "m", "b", 30), 83.3);
    assert_eq!(pct(&db, "m", "a", 30), 50.0);
    assert_eq!(pct(&db, "m", "c", 30), 16.7);
    assert_eq!(get(&db, "SELECT total::DOUBLE FROM metric_reference WHERE metric = 'm' AND role = 'JUNGLE' AND period_days = 7 AND score = '-infinity'::DOUBLE"), 2.0);
    // the reference is stored for every period
    assert_eq!(get(&db, "SELECT total::DOUBLE FROM metric_reference WHERE metric = 'm' AND role = 'JUNGLE' AND period_days = 30 AND score = '-infinity'::DOUBLE"), 3.0);
    assert_eq!(get(&db, "SELECT count(*)::DOUBLE FROM metric_periods"), 2.0);
}

/// Between two passes with nothing new, only the players with a game that left a period since the last one
/// are computed again, and they get what a pass from scratch gives.
#[test]
fn players_with_a_game_leaving_a_period_are_computed_again() {
    let db = db();
    let ms = metrics();
    let deps = vec![
        Deps {
            raw: true,
            ..Deps::default()
        };
        ms.len()
    ];
    let db_name: String = db
        .with(|c| Ok(c.query_row("SELECT current_database()", [], |r| r.get(0))?))
        .unwrap();
    let stage = Stage {
        deps: &deps,
        params: String::new(),
        db_name,
        arrival: false,
        rank_interval_us: 0,
        ratings_sig: String::new(),
    };
    build_stage(&db, &ms, Some(&stage), &BTreeSet::new()).unwrap();
    let rows = |db: &Db, who: &str| -> String {
        db.with(|c| {
            Ok(c.query_row(
                &format!(
                    "SELECT string_agg(concat_ws(' ', metric, role, period_days, games, avg_value, stddev), ', ' ORDER BY metric, period_days)
                     FROM metric_player WHERE player_id = pw_player_id('{who}')"
                ),
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap()
    };
    let fresh: Vec<String> = ["a", "b", "c"].iter().map(|p| rows(&db, p)).collect();
    // The last aggregation was 15 days ago (games 7 to 22 days old have left the 7-day period since), and every
    // average went stale.
    db.with(|c| {
        Ok(c.execute_batch(
            "UPDATE _state_metrics SET value = (epoch_us(get_current_timestamp()) - 15 * 86400000000)::VARCHAR WHERE key = 'agg_now';
             UPDATE _state_metrics SET value = 'another day' WHERE key = 'stage';
             UPDATE metric_player SET avg_value = -1;",
        )?)
    })
    .unwrap();
    build_stage(&db, &ms, Some(&stage), &BTreeSet::new()).unwrap();
    // b and c played 20 and 21 days ago: computed again; a did not, and keeps what it had
    assert_eq!(rows(&db, "b"), fresh[1]);
    assert_eq!(rows(&db, "c"), fresh[2]);
    assert_eq!(
        get(
            &db,
            "SELECT max(avg_value) FROM metric_player WHERE player_id = pw_player_id('a')"
        ),
        -1.0
    );
}

#[test]
fn direction_orders_the_percentile() {
    let db = db();
    // `l` is lower-is-better on the same values: the ranking flips
    assert_eq!(pct(&db, "l", "b", 30), 16.7);
    assert_eq!(pct(&db, "l", "c", 30), 83.3);
    // player grain: only the longest period, `none` ranks by position (higher value, higher percentile)
    assert_eq!(
        get(
            &db,
            "SELECT count(*)::DOUBLE FROM metric_player WHERE metric = 'p' AND period_days = 7"
        ),
        0.0
    );
    assert_eq!(pct(&db, "p", "b", 30), 75.0);
    assert_eq!(pct(&db, "p", "a", 30), 25.0);
    assert_eq!(get(&db, "SELECT count(*)::DOUBLE FROM metric_catalog WHERE metric = 'p' AND direction = 'none' AND grain = 'player'"), 1.0);
    assert_eq!(
        get(
            &db,
            "SELECT count(*)::DOUBLE FROM metric_catalog WHERE featured"
        ),
        1.0
    );
}

#[test]
fn stddev_and_reference_minimum() {
    let db = db();
    db.with(|c| Ok(c.execute_batch("SET VARIABLE percentile_min_games = 3")?))
        .unwrap();
    build(&db, &[parse_metric("m", "SELECT pw_player_id(puuid) AS player_id, pw_match_key(match_id) AS match_key, role, value FROM (VALUES ('a','EUW1_1','JUNGLE',2.0),('a','EUW1_2','JUNGLE',4.0),('b','EUW1_1','JUNGLE',10.0),('b','EUW1_2','JUNGLE',10.0),('c','EUW1_4','JUNGLE',1.0)) t(puuid, match_id, role, value)").unwrap()]).unwrap();
    assert_eq!(
        get(
            &db,
            "SELECT avg_value FROM metric_player WHERE player_id = pw_player_id('a') AND period_days = 30"
        ),
        3.0
    );
    assert_eq!(
        get(
            &db,
            "SELECT stddev FROM metric_player WHERE player_id = pw_player_id('a') AND period_days = 30"
        ),
        1.0
    );
    assert_eq!(
        get(
            &db,
            "SELECT stddev FROM metric_player WHERE player_id = pw_player_id('b') AND period_days = 30"
        ),
        0.0
    );
    // nobody has 3 games: no reference, no percentile
    assert_eq!(
        get(&db, "SELECT count(*)::DOUBLE FROM player_percentiles"),
        0.0
    );
    assert_eq!(
        get(
            &db,
            "SELECT coalesce(max(total), 0)::DOUBLE FROM metric_reference"
        ),
        0.0
    );
}

#[test]
fn no_percentile_under_the_minimum_games() {
    let db = db();
    // 30 days: a and b have 3 games, c has 2
    db.with(|c| Ok(c.execute_batch("SET VARIABLE percentile_min_games = 3")?))
        .unwrap();
    build(&db, &[parse_metric("m", "SELECT pw_player_id(puuid) AS player_id, pw_match_key(match_id) AS match_key, role, value FROM (VALUES ('a','EUW1_1','JUNGLE',10.0),('a','EUW1_2','JUNGLE',20.0),('a','EUW1_3','JUNGLE',40.0),('b','EUW1_1','JUNGLE',1.0),('b','EUW1_2','JUNGLE',3.0),('b','EUW1_4','JUNGLE',100.0),('c','EUW1_4','JUNGLE',500.0),('c','EUW1_5','JUNGLE',700.0)) t(puuid, match_id, role, value)").unwrap()]).unwrap();
    // c's average is the highest, but 2 games are under the minimum
    assert_eq!(
        get(
            &db,
            "SELECT count(*)::DOUBLE FROM player_percentiles WHERE player_id = pw_player_id('c')"
        ),
        0.0
    );
    assert_eq!(
        get(
            &db,
            "SELECT count(*)::DOUBLE FROM metric_player WHERE player_id = pw_player_id('c')"
        ),
        1.0
    );
    assert_eq!(
        get(
            &db,
            "SELECT count(tenths[1])::DOUBLE FROM player_percentiles WHERE player_id = pw_player_id('a')"
        ),
        2.0,
        "7 and 30 days"
    );
    // and it is absent from the percentiles the list reads
    assert_eq!(
        get(
            &db,
            "SELECT count(*)::DOUBLE FROM player_percentiles WHERE player_id = pw_player_id('c')"
        ),
        0.0
    );
    assert_eq!(
        get(
            &db,
            "SELECT count(*)::DOUBLE FROM player_percentiles WHERE player_id = pw_player_id('a')"
        ),
        2.0
    );
}

#[test]
fn a_slow_step_is_reported_against_its_median() {
    let db = memory_db();
    let run = |model: &str, outcome: &'static str, ms: f64| Run {
        model: model.into(),
        outcome,
        ms,
        rows: Some(1),
    };
    // no history: nothing to compare with
    assert!(record_runs(&db, &[run("x", "full", 9000.0)])
        .unwrap()
        .is_empty());
    for _ in 0..4 {
        record_runs(
            &db,
            &[run("x", "full", 1000.0), run("x", "appended", 100.0)],
        )
        .unwrap();
    }
    // the median of the full passes is 1 s (the 9 s one counts for one of five)
    assert!(record_runs(&db, &[run("x", "full", 1900.0)])
        .unwrap()
        .is_empty());
    let warned = record_runs(&db, &[run("x", "full", 2600.0)]).unwrap();
    assert_eq!(warned.len(), 1);
    assert!(warned[0].contains("x took 2.6 s"), "{}", warned[0]);
    // an incremental pass is only compared with the incremental ones, and a tiny step is never reported
    assert!(record_runs(&db, &[run("x", "appended", 150.0)])
        .unwrap()
        .is_empty());
    assert!(record_runs(&db, &[run("y", "full", 50.0)])
        .unwrap()
        .is_empty());
    let n: f64 = get(
        &db,
        "SELECT count(*)::DOUBLE FROM _run_stats WHERE model = 'x'",
    );
    assert_eq!(n, 1.0 + 8.0 + 2.0 + 1.0);
}

#[test]
fn periods_come_from_the_params() {
    let db = memory_db();
    let read = |v: &str| {
        db.with(|c| {
            c.execute_batch(&format!("SET VARIABLE periods_days = {v}"))?;
            periods(c)
        })
    };
    assert_eq!(read("'30, 7,14'").unwrap(), vec![7, 14, 30]);
    assert_eq!(read("10").unwrap(), vec![10]);
    assert!(read("'x'").is_err());
    assert!(read("0").is_err());
    assert_eq!(memory_db().with(periods).unwrap(), DEFAULT_PERIODS.to_vec());
}
