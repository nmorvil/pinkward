//! Tests spanning the catalog, the players page and the player sheet.
use super::http::BadRequest;
use super::{
    metric_catalog, player_detail_with, players_page, rating_catalog, DetailQuery, PlayersQuery,
};
use crate::db::{Db, Readers};
use crate::metrics::fixture;
use serde_json::{json, Value};

fn page(db: &Db, query: &str) -> Value {
    let q: PlayersQuery = serde_urlencoded_like(query);
    db.read(|c| players_page(c, &q)).unwrap()
}

/// Minimal `a=b&c=d` parser (no escapes): the fixture queries are plain.
fn serde_urlencoded_like(query: &str) -> PlayersQuery {
    let mut q = PlayersQuery::default();
    for kv in query.split('&').filter(|s| !s.is_empty()) {
        let (k, v) = kv.split_once('=').unwrap();
        let v = Some(v.to_string());
        match k {
            "period" => q.period = v,
            "role" => q.role = v,
            "q" => q.q = v,
            "tracked" => q.tracked = v,
            "sort" => q.sort = v,
            "dir" => q.dir = v,
            "limit" => q.limit = v,
            "offset" => q.offset = v,
            "champion" => q.champion = v,
            "tier" => q.tier = v,
            "lp_min" => q.lp_min = v,
            "lp_max" => q.lp_max = v,
            "ids" => q.ids = v,
            _ => panic!("{k}"),
        }
    }
    q
}

fn names(v: &Value) -> Vec<&str> {
    v["players"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["puuid"].as_str().unwrap())
        .collect()
}

fn detail(db: &Db, period: &str, role: &str, champion: &str) -> Value {
    let opt = |s: &str| (!s.is_empty()).then(|| s.to_string());
    let q = DetailQuery {
        period: opt(period),
        role: opt(role),
        champion: opt(champion),
    };
    db.read(|c| player_detail_with(c, "a", &q))
        .unwrap()
        .unwrap()
}

#[test]
fn ratings_in_the_catalog_the_list_and_the_detail() {
    use crate::ratings::fixture::{db, rating};
    let db = db(&[
        rating(
            "r",
            "label = \"R\"\n[weights]\nm = 1\n[weights.JUNGLE]\nl = 2",
        ),
        rating("s", "[weights]\nm = 1"),
    ]);
    // metrics carry their abbreviated label (the label when the file has none)
    let metrics = db.read(metric_catalog).unwrap();
    assert_eq!(metrics[0]["short"], metrics[0]["label"]);
    let cat = db.read(rating_catalog).unwrap();
    assert_eq!(cat.as_array().unwrap().len(), 2);
    assert_eq!(cat[0]["label"], "R");
    assert_eq!(cat[0]["weights"]["common"], json!({ "m": 1.0 }));
    assert_eq!(
        cat[0]["weights"]["roles"],
        json!({ "JUNGLE": { "l": 2.0, "m": 1.0 } })
    );
    assert_eq!(cat[1]["weights"]["roles"], json!({}));
    // sorted by a rating: s is m alone, shrunk: b 62.5, a 50, c 40.5
    let by = page(&db, "sort=rating:s");
    assert_eq!(names(&by), ["b", "a", "c"]);
    assert_eq!(by["players"][0]["ratings"]["s"], 62.5);
    assert_eq!(by["players"][1]["ratings"]["s"], 50.0);
    assert_eq!(names(&page(&db, "sort=rating:s&dir=asc")), ["c", "a", "b"]);
    // r on jungle is l alone: the order flips
    assert_eq!(names(&page(&db, "sort=rating:r")), ["c", "a", "b"]);
    assert_eq!(
        page(&db, "")["players"][0]["ratings"]
            .as_object()
            .unwrap()
            .len(),
        2
    );
    // 7 days: only a and b
    assert_eq!(names(&page(&db, "sort=rating:s&period=7")).len(), 2);
    // champion filter: players rated on Nidalee (2+ games), best first, with the rating and games
    let n = page(&db, "champion=nidalee&sort=rating:s");
    assert_eq!(names(&n), ["a", "c", "b"]);
    assert_eq!(n["total"], 3);
    assert_eq!(n["players"][0]["champion_games"], 2);
    assert_eq!(n["players"][0]["champion_role"], "JUNGLE");
    assert_eq!(n["players"][0]["champion_rating"], 45.2);
    assert_eq!(
        n["players"][0]["ratings"]["s"], 50.0,
        "the role rating is still given"
    );
    // without a sort it ranks by the default (first: r, which weighs l, lower-is-better) rating
    assert_eq!(names(&page(&db, "champion=Nidalee")), ["b", "c", "a"]);
    assert_eq!(
        names(&page(&db, "champion=Nidalee&dir=asc")),
        ["a", "c", "b"]
    );
    // a champion nobody has enough games on, and a role nobody has
    assert_eq!(page(&db, "champion=Lee Sin")["total"], 0);
    assert_eq!(page(&db, "champion=Nidalee&role=TOP")["total"], 0);
    assert_eq!(
        names(&page(&db, "champion=Nidalee&role=JUNGLE&tracked=true")),
        ["a"]
    );
    // unknown rating
    let q = serde_urlencoded_like("sort=rating:zzz");
    assert!(db
        .read(|c| players_page(c, &q))
        .unwrap_err()
        .downcast_ref::<BadRequest>()
        .is_some());
    // detail: the rating of every champion of the role, all champions first
    let d = detail(&db, "", "", "");
    let r: Vec<_> = d["ratings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["rating"].as_str().unwrap(), r["champion"].as_str()))
        .collect();
    assert_eq!(
        r,
        [
            ("r", None),
            ("r", Some("Nidalee")),
            ("s", None),
            ("s", Some("Nidalee"))
        ]
    );
    assert_eq!(d["ratings"][2]["games"], 3);
    assert_eq!(d["ratings"][2]["score"], 50.0);
    assert_eq!(d["ratings"][2]["coverage"], 1.0);
    assert_eq!(detail(&db, "", "TOP", "")["ratings"], json!([]));
    // the champions of the sheet with their featured percentiles (rating_min_games = 2: Nidalee only)
    let cm = d["champion_metrics"].as_array().unwrap();
    assert_eq!(cm.len(), 1);
    assert_eq!(
        (cm[0]["champion"].as_str(), cm[0]["games"].as_i64()),
        (Some("Nidalee"), Some(2))
    );
    assert_eq!(cm[0]["metrics"], json!({ "m": 33.3 }));
    assert_eq!(
        detail(&db, "", "JUNGLE", "Nidalee")["champion_metrics"],
        json!([])
    );
    assert_eq!(detail(&db, "", "TOP", "")["champion_metrics"], json!([]));
}

#[test]
fn request_values_are_bound_as_parameters() {
    use crate::ratings::fixture::{db, rating};
    let db = db(&[rating("r", "[weights]\nm = 1")]);
    let trapped_role = "TOP' OR '1'='1";
    let trapped_champion = "x'); DROP TABLE players; --";
    let trapped_puuid = "a' OR '1'='1";
    let trapped_ids = "a', b', x'); DROP TABLE players; --";

    assert_eq!(page(&db, &format!("role={trapped_role}"))["total"], 0);
    assert_eq!(page(&db, &format!("q={trapped_role}"))["total"], 0);
    assert_eq!(
        page(&db, &format!("champion={trapped_champion}"))["total"],
        0
    );
    assert_eq!(page(&db, &format!("ids={trapped_ids}"))["total"], 0);

    let q = DetailQuery {
        period: None,
        role: Some(trapped_role.to_string()),
        champion: None,
    };
    let d = db
        .read(|c| player_detail_with(c, "a", &q))
        .unwrap()
        .unwrap();
    assert_eq!(d["metrics"], json!([]));
    assert_eq!(d["champion_metrics"], json!([]));

    let q = DetailQuery {
        period: None,
        role: Some("JUNGLE".into()),
        champion: Some(trapped_champion.to_string()),
    };
    let d = db
        .read(|c| player_detail_with(c, "a", &q))
        .unwrap()
        .unwrap();
    assert_eq!(d["metrics"], json!([]));

    assert!(db
        .read(|c| player_detail_with(c, trapped_puuid, &DetailQuery::default()))
        .unwrap()
        .is_none());

    let players: i64 = db
        .read(|c| Ok(c.query_row("SELECT count(*) FROM players", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(players, 3);
}

#[test]
fn readers_are_not_held_up_by_the_writer() {
    let db = fixture::db();
    let readers = Readers::new(&db, 2).unwrap();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let writer = {
        let db = db.clone();
        std::thread::spawn(move || {
            db.write(|c| {
                c.execute_batch("CREATE OR REPLACE TABLE late AS SELECT 1 AS x")?;
                started_tx.send(()).unwrap();
                // the writer keeps its lock until the reader is done: a reader that needed it would wait here
                done_rx
                    .recv_timeout(std::time::Duration::from_secs(20))
                    .map_err(|_| anyhow::anyhow!("the reader was blocked by the writer"))
            })
        })
    };
    started_rx.recv().unwrap();
    let total = readers
        .with(|c| players_page(c, &PlayersQuery::default()))
        .unwrap();
    assert_eq!(total["total"], 3);
    done_tx.send(()).unwrap();
    writer.join().unwrap().unwrap();
    // what the writer committed is visible to readers
    let n: i64 = readers
        .with(|c| Ok(c.query_row("SELECT count(*) FROM late", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(n, 1);
}
