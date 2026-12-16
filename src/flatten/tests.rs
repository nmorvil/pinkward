//! Unit tests for flattening fixtures, value types, name collisions and Parquet lot writing.
use super::Batch;
use arrow::array::{Float64Array, StringArray};
use arrow::datatypes::{DataType, TimeUnit};
use arrow::record_batch::RecordBatch;
use duckdb::Connection;
use serde_json::{json, Value};
use std::path::Path;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name),
    )
    .unwrap()
}

fn names(b: &RecordBatch) -> Vec<String> {
    b.schema()
        .fields()
        .iter()
        .map(|f| f.name().clone())
        .collect()
}

fn ty(b: &RecordBatch, col: &str) -> DataType {
    b.schema().field_with_name(col).unwrap().data_type().clone()
}

#[test]
fn fixtures_give_expected_columns_and_types() {
    let mut b = Batch::default();
    b.add("match", "EUW1_1", 1, &fixture("match-EUW1_1.json"))
        .unwrap();
    b.add("timeline", "EUW1_1", 1, &fixture("timeline-EUW1_1.json"))
        .unwrap();
    b.add("league", "puuid-1", 1, &fixture("league-puuid-1.json"))
        .unwrap();
    b.add("account", "puuid-1", 1, &fixture("account-puuid-1.json"))
        .unwrap();

    let m = b.table("riot_matches").unwrap();
    assert_eq!(m.num_rows(), 1);
    assert_eq!(ty(&m, "match_id"), DataType::Utf8);
    assert_eq!(
        ty(&m, "collected_at"),
        DataType::Timestamp(TimeUnit::Microsecond, None)
    );
    assert_eq!(ty(&m, "gameDuration"), DataType::Int64);
    assert_eq!(ty(&m, "gameVersion"), DataType::Utf8);
    assert!(m.schema().field_with_name("participants").is_err());

    let p = b.table("riot_participants").unwrap();
    assert_eq!(p.num_rows(), 10);
    assert_eq!(ty(&p, "win"), DataType::Boolean);
    assert_eq!(ty(&p, "kills"), DataType::Int64);
    assert_eq!(ty(&p, "puuid"), DataType::Utf8);

    // the account JSON has its own `puuid`: it must not collide with the key column
    let a = b.table("riot_accounts").unwrap();
    assert_eq!(&names(&a)[..2], ["puuid", "collected_at"]);
    assert!(names(&a).contains(&"puuid_2".to_string()));
    assert!(names(&a).contains(&"gameName".to_string()));

    let f = b.table("riot_frames").unwrap();
    assert_eq!(f.num_rows(), 160);
    assert_eq!(ty(&f, "minute"), DataType::Int32);
    assert_eq!(
        ty(&f, "damageStats_totalDamageDoneToChampions"),
        DataType::Int64
    );
    assert!(b.table("riot_league").unwrap().num_rows() >= 1);
}

#[test]
fn timeline_events_and_kill_damage() {
    let tl = json!({"info": {"frames": [
        {"participantFrames": {}, "events": [
            {"type": "WARD_PLACED", "timestamp": 10, "position": {"x": 1, "y": 2}},
            {"type": "CHAMPION_KILL", "timestamp": 20, "killerId": 3, "assistingParticipantIds": [1, 2],
             "victimDamageDealt": [{"name": "A", "magicDamage": 5}, {"name": "B", "magicDamage": 6.5}],
             "victimDamageReceived": [{"name": "C", "magicDamage": 1}]}
        ]}
    ]}});
    let mut b = Batch::default();
    b.add_value("timeline", "EUW1_9", 7, &tl).unwrap();
    let e = b.table("riot_events").unwrap();
    assert_eq!(e.num_rows(), 2);
    assert_eq!(ty(&e, "position_x"), DataType::Int64);
    assert!(
        matches!(ty(&e, "assistingParticipantIds"), DataType::List(f) if f.data_type() == &DataType::Int64)
    );
    assert!(e.schema().field_with_name("victimDamageDealt").is_err());
    let k = b.table("riot_kill_damage").unwrap();
    assert_eq!(k.num_rows(), 3);
    assert_eq!(ty(&k, "magicDamage"), DataType::Float64);
    assert_eq!(ty(&k, "event_index"), DataType::Int32);
    assert_eq!(
        &names(&k)[..5],
        [
            "match_id",
            "collected_at",
            "minute",
            "event_index",
            "direction"
        ]
    );
}

#[test]
fn case_insensitive_names_get_a_suffix() {
    let mut b = Batch::default();
    let info =
        json!({"gameDuration": 1, "Match_ID": "x", "riotIdTagline": "a", "riotIdTagLine": "b"});
    b.add_value("match", "EUW1_1", 1, &json!({"info": info}))
        .unwrap();
    let m = b.table("riot_matches").unwrap();
    assert_eq!(
        names(&m),
        [
            "match_id",
            "collected_at",
            "Match_ID_2",
            "gameDuration",
            "riotIdTagLine",
            "riotIdTagline_2"
        ]
    );
}

#[test]
fn integers_and_decimals_in_one_batch_become_double() {
    let mut b = Batch::default();
    let mk = |v: Value| json!({"info": {"participants": [{"x": v}]}});
    b.add_value("match", "m1", 1, &mk(json!(3))).unwrap();
    b.add_value("match", "m2", 1, &mk(json!(2.5))).unwrap();
    let p = b.table("riot_participants").unwrap();
    assert_eq!(ty(&p, "x"), DataType::Float64);
    let x = p
        .column_by_name("x")
        .unwrap()
        .as_any()
        .downcast_ref::<Float64Array>()
        .unwrap()
        .clone();
    assert_eq!((x.value(0), x.value(1)), (3.0, 2.5));
}

#[test]
fn mixed_types_fall_back_to_text_and_object_lists_to_json() {
    let mut b = Batch::default();
    let mk = |v: Value| json!({"info": {"participants": [{"x": v, "styles": [{"a": 1}], "gone": null}]}});
    b.add_value("match", "m1", 1, &mk(json!("a"))).unwrap();
    b.add_value("match", "m2", 1, &mk(json!(7))).unwrap();
    let p = b.table("riot_participants").unwrap();
    assert_eq!(ty(&p, "x"), DataType::Utf8);
    assert_eq!(ty(&p, "styles"), DataType::Utf8);
    assert_eq!(ty(&p, "gone"), DataType::Utf8);
    let x = p
        .column_by_name("x")
        .unwrap()
        .as_any()
        .downcast_ref::<StringArray>()
        .unwrap()
        .clone();
    assert_eq!((x.value(0), x.value(1)), ("a", "7"));
    let st = p
        .column_by_name("styles")
        .unwrap()
        .as_any()
        .downcast_ref::<StringArray>()
        .unwrap()
        .clone();
    assert_eq!(st.value(0), r#"[{"a":1}]"#);
}

#[test]
fn lots_with_different_schemas_are_read_together() {
    let dir = std::env::temp_dir().join(format!("pinkward-schema-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mk = |v: Value, extra: Option<Value>| {
        let mut p = json!({"x": v, "ids": [1, 2]});
        if let Some(e) = extra {
            p["added"] = e;
        }
        json!({"info": {"participants": [p]}})
    };
    let mut b1 = Batch::default();
    b1.add_value("match", "m1", 1_000_000, &mk(json!(3), None))
        .unwrap();
    b1.write(&dir, "2026-12-13", "lot-1.parquet").unwrap();
    let mut b2 = Batch::default();
    b2.add_value(
        "match",
        "m2",
        2_000_000,
        &mk(json!(2.5), Some(json!("new"))),
    )
    .unwrap();
    b2.write(&dir, "2026-12-14", "lot-2.parquet").unwrap();
    assert!(!dir
        .join("riot_participants/date=2026-12-14/lot-2.parquet.tmp")
        .exists());

    let conn = Connection::open_in_memory().unwrap();
    let files = ["2026-12-13/lot-1", "2026-12-14/lot-2"]
        .iter()
        .map(|f| {
            let (d, n) = f.split_once('/').unwrap();
            format!("'{}/riot_participants/date={d}/{n}.parquet'", dir.display())
        })
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT x, added, len(ids) FROM read_parquet([{files}], union_by_name = true, hive_partitioning = false) ORDER BY match_id"
    );
    let mut st = conn.prepare(&sql).unwrap();
    let rows: Vec<(f64, Option<String>, i64)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(rows, [(3.0, None, 2), (2.5, Some("new".to_string()), 2)]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn flattens_data_dragon_items() {
    let doc = json!({"version": "16.24.1", "data": {
        "1001": {"name": "Boots", "description": "<b>skipped</b>", "gold": {"base": 300, "total": 300, "purchasable": true}, "tags": ["Boots"]},
        "3031": {"name": "Infinity Edge", "gold": {"base": 625, "total": 3500, "purchasable": true}, "from": ["1018", "1038"], "depth": 3}
    }});
    let mut b = Batch::default();
    b.add_value("items", "", 0, &doc).unwrap();
    let t = b.table("riot_items").unwrap();
    assert_eq!(t.num_rows(), 2);
    let n = names(&t);
    for c in [
        "item_id",
        "version",
        "name",
        "gold_total",
        "gold_base",
        "gold_purchasable",
        "from",
        "tags",
        "depth",
    ] {
        assert!(n.contains(&c.to_string()), "{c} missing from {n:?}");
    }
    assert!(!n.contains(&"description".to_string()));
}
