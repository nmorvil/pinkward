//! Tests spanning the catalog, the players page and the player sheet.
use super::http::BadRequest;
use super::{
    metric_catalog, plane_metric, plane_names, plane_puuid, plane_roster, plane_rows,
    player_detail_with, players_page, rating_catalog, DetailQuery, PlayersQuery,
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

fn u32_at(buf: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(buf[offset..offset + 4].try_into().unwrap())
}

fn u16_at(buf: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(buf[offset..offset + 2].try_into().unwrap())
}

struct Roster {
    n: usize,
    period_days: u32,
    ids: Vec<u32>,
    lp: Vec<u16>,
    games: Vec<u16>,
    roles: Vec<u8>,
    tiers: Vec<u8>,
    flags: Vec<u8>,
}

fn decode_roster(buf: &[u8]) -> Roster {
    assert_eq!(&buf[..4], b"PWP1");
    let n = u32_at(buf, 4) as usize;
    let period_days = u32_at(buf, 8);
    assert_eq!(u32_at(buf, 12), 0, "reserved");
    assert_eq!(buf.len(), 16 + n * 11, "column lengths");
    let mut off = 16;
    let ids: Vec<u32> = (0..n).map(|i| u32_at(buf, off + i * 4)).collect();
    off += n * 4;
    let lp: Vec<u16> = (0..n).map(|i| u16_at(buf, off + i * 2)).collect();
    off += n * 2;
    let games: Vec<u16> = (0..n).map(|i| u16_at(buf, off + i * 2)).collect();
    off += n * 2;
    let roles = buf[off..off + n].to_vec();
    off += n;
    let tiers = buf[off..off + n].to_vec();
    off += n;
    let flags = buf[off..off + n].to_vec();
    Roster {
        n,
        period_days,
        ids,
        lp,
        games,
        roles,
        tiers,
        flags,
    }
}

fn decode_metric(buf: &[u8]) -> (usize, u32, Vec<u16>) {
    assert_eq!(&buf[..4], b"PWM1");
    let n = u32_at(buf, 4) as usize;
    let period_days = u32_at(buf, 8);
    assert_eq!(u32_at(buf, 12), 0, "reserved");
    assert_eq!(buf.len(), 16 + n * 2);
    let values = (0..n).map(|i| u16_at(buf, 16 + i * 2)).collect();
    (n, period_days, values)
}

#[test]
fn plane_roster_metric_names_and_puuid() {
    let db = fixture::db();
    let roster = db.write(|c| plane_roster(c, None)).unwrap();
    let r = decode_roster(&roster);
    assert_eq!(r.n, 3);
    assert_eq!(r.period_days, 30);
    assert_eq!(r.ids, (1..=r.n as u32).collect::<Vec<_>>(), "rows numbered");
    assert_eq!(r.roles, vec![1, 1, 1], "all JUNGLE");
    let order: Vec<String> = db
        .read(|c| {
            let mut stmt = c.prepare(
                "SELECT puuid FROM player_list WHERE period_days = 30 ORDER BY player_id",
            )?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .unwrap();
    let idx = |puuid: &str| order.iter().position(|p| p == puuid).unwrap();
    let a = idx("a");
    let b = idx("b");
    let c = idx("c");
    assert_eq!(
        (r.roles[a], r.tiers[a], r.lp[a], r.games[a], r.flags[a]),
        (1, 7, 500, 3, 1)
    );
    assert_eq!((r.tiers[b], r.lp[b], r.flags[b]), (9, 800, 0));
    assert_eq!((r.tiers[c], r.lp[c], r.games[c]), (7, 100, 2));

    // the metric column follows the roster order and matches player_list.tenths
    let m = db.write(|c| plane_metric(c, None, "m")).unwrap().unwrap();
    let (n, days, values) = decode_metric(&m);
    assert_eq!((n, days), (r.n, r.period_days));
    let expected: Vec<Option<i32>> = db
        .read(|c| {
            let mut stmt = c.prepare(
                "SELECT tenths[list_position(
                     (SELECT list(metric ORDER BY metric) FROM metric_catalog), 'm')]::INTEGER
                 FROM player_list WHERE period_days = 30 ORDER BY player_id",
            )?;
            let rows = stmt
                .query_map([], |row| row.get(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .unwrap();
    for (i, tenths) in expected.iter().enumerate() {
        let want = tenths.map_or(65535, |t| t as u16);
        assert_eq!(values[i], want);
    }
    assert_eq!(values[a], 500);

    // a missing percentile is 65535 (c has no player-grain metric p)
    let p = db.write(|c| plane_metric(c, None, "p")).unwrap().unwrap();
    let (_, _, values) = decode_metric(&p);
    assert_eq!(values[c], 65535);
    assert_ne!(values[a], 65535);
    assert!(db
        .read(|c| plane_metric(c, None, "nope"))
        .unwrap()
        .is_none());

    // names: offsets split the UTF-8 blob into the roster's riot ids
    let names = db.write(|c| plane_names(c, None)).unwrap();
    assert_eq!(&names[..4], b"PWN1");
    let n = u32_at(&names, 4) as usize;
    assert_eq!(n, r.n);
    assert_eq!(u32_at(&names, 8), 30);
    let bytes = u32_at(&names, 12) as usize;
    assert_eq!(names.len(), 16 + (n + 1) * 4 + bytes);
    let offsets: Vec<u32> = (0..=n).map(|i| u32_at(&names, 16 + i * 4)).collect();
    assert_eq!(offsets[0], 0);
    assert_eq!(offsets[n] as usize, bytes);
    assert!(offsets.windows(2).all(|w| w[0] <= w[1]));
    let blob = &names[16 + (n + 1) * 4..];
    let decoded: Vec<&str> = (0..n)
        .map(|i| std::str::from_utf8(&blob[offsets[i] as usize..offsets[i + 1] as usize]).unwrap())
        .collect();
    let riot_ids: Vec<String> = db
        .read(|c| {
            let mut stmt = c.prepare(
                "SELECT riot_id FROM player_list WHERE period_days = 30 ORDER BY player_id",
            )?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .unwrap();
    assert_eq!(
        decoded,
        riot_ids.iter().map(String::as_str).collect::<Vec<_>>()
    );
    assert_eq!(decoded[a], "A#1");

    // the puuid of a roster row (1-based)
    let row = |i: usize| (i + 1).to_string();
    assert_eq!(
        db.write(|c| plane_puuid(c, None, &row(a))).unwrap(),
        Some("a".to_string())
    );
    assert_eq!(
        db.write(|c| plane_puuid(c, None, &row(b))).unwrap(),
        Some("b".to_string())
    );
    assert_eq!(db.write(|c| plane_puuid(c, None, "0")).unwrap(), None);
    assert_eq!(db.write(|c| plane_puuid(c, None, "999999")).unwrap(), None);
}

#[test]
fn plane_rows_resolve_puuids_to_roster_rows() {
    let db = fixture::db();
    let order = |days: u32| -> Vec<String> {
        db.read(|c| {
            let mut stmt = c.prepare(&format!(
                "SELECT puuid FROM player_list WHERE period_days = {days} ORDER BY player_id"
            ))?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .unwrap()
    };
    let row = |order: &[String], puuid: &str| -> u32 {
        (order.iter().position(|p| p == puuid).unwrap() + 1) as u32
    };
    let month = order(30);
    let mut expected = vec![row(&month, "a"), row(&month, "c")];
    expected.sort();
    assert_eq!(
        db.read(|c| plane_rows(c, None, "c,a,unknown")).unwrap(),
        expected,
        "roster order, unknown left out"
    );
    assert_eq!(
        db.read(|c| plane_rows(c, None, "c,c,a")).unwrap(),
        expected,
        "duplicates kept once"
    );
    assert_eq!(
        db.read(|c| plane_rows(c, None, "")).unwrap(),
        Vec::<u32>::new()
    );
    assert_eq!(
        db.read(|c| plane_rows(c, None, "unknown")).unwrap(),
        Vec::<u32>::new()
    );
    let week = order(7);
    let mut expected = vec![row(&week, "a"), row(&week, "b")];
    expected.sort();
    assert_eq!(
        db.read(|c| plane_rows(c, Some("7"), "b,c,a")).unwrap(),
        expected,
        "rows are numbered over the period's roster"
    );
    assert_eq!(
        db.read(|c| plane_rows(c, Some("7"), "c")).unwrap(),
        Vec::<u32>::new(),
        "c has no game in the period"
    );
    let many: String = (0..501)
        .map(|i| format!("p{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let err = db.read(|c| plane_rows(c, None, &many)).unwrap_err();
    assert!(err.downcast_ref::<BadRequest>().is_some(), "{err}");
}

#[tokio::test]
async fn plane_routes_cache_content_type_headers_and_gzip() {
    let db = fixture::db();
    let a_row: i64 = db
        .read(|c| {
            Ok(c.query_row(
                "SELECT n FROM (SELECT puuid, row_number() OVER (ORDER BY player_id) AS n
                     FROM player_list WHERE period_days = 30) WHERE puuid = 'a'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    let app = super::router(Readers::new(&db, 2).unwrap());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let http = reqwest::Client::new();
    let url = format!("{base}/api/plane");

    let first = http.get(&url).send().await.unwrap();
    assert_eq!(first.status(), 200);
    assert_eq!(
        first.headers()["content-type"].to_str().unwrap(),
        "application/octet-stream"
    );
    let etag = first.headers()["etag"].to_str().unwrap().to_string();
    let version = first.headers()["x-pinkward-data"]
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        etag.ends_with(&format!("-{version}\"")),
        "{etag} / {version}"
    );
    let body = first.bytes().await.unwrap();
    assert_eq!(&body[..4], b"PWP1");

    // the cache hit returns the same bytes and keeps the binary content type
    let again = http.get(&url).send().await.unwrap();
    let timing = again
        .headers()
        .get_all("server-timing")
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect::<Vec<_>>()
        .join(", ");
    assert!(timing.contains("cache;dur=0"), "{timing}");
    assert_eq!(
        again.headers()["content-type"].to_str().unwrap(),
        "application/octet-stream"
    );
    assert_eq!(again.headers()["etag"].to_str().unwrap(), etag);
    assert_eq!(again.bytes().await.unwrap(), body);

    let revalidated = http
        .get(&url)
        .header("if-none-match", &etag)
        .send()
        .await
        .unwrap();
    assert_eq!(revalidated.status(), 304);
    assert_eq!(
        revalidated.headers()["x-pinkward-data"].to_str().unwrap(),
        version
    );

    // compression wraps the API routes
    let gzip = http
        .get(&url)
        .header("accept-encoding", "gzip")
        .send()
        .await
        .unwrap();
    assert_eq!(gzip.status(), 200);
    assert_eq!(gzip.headers()["content-encoding"].to_str().unwrap(), "gzip");
    assert_eq!(
        gzip.headers()["content-type"].to_str().unwrap(),
        "application/octet-stream"
    );
    let compressed = gzip.bytes().await.unwrap();
    assert_eq!(&compressed[..2], &[0x1f, 0x8b]);

    // unknown metric: 404 JSON error, still tagged with the data version
    let bad = http
        .get(format!("{base}/api/plane/metric?metric=nope"))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 404);
    assert!(bad.headers()["content-type"]
        .to_str()
        .unwrap()
        .starts_with("application/json"));
    assert_eq!(bad.headers()["x-pinkward-data"].to_str().unwrap(), version);
    let bad_body: Value = serde_json::from_str(&bad.text().await.unwrap()).unwrap();
    assert_eq!(bad_body["error"], "unknown metric");

    // puuid lookup over HTTP
    let puuid = http
        .get(format!("{base}/api/plane/puuid/{a_row}?period=30"))
        .send()
        .await
        .unwrap();
    assert_eq!(puuid.status(), 200);
    assert_eq!(
        puuid.headers()["x-pinkward-data"].to_str().unwrap(),
        version
    );
    let puuid_body: Value = serde_json::from_str(&puuid.text().await.unwrap()).unwrap();
    assert_eq!(puuid_body["puuid"], "a");

    // watched players: puuids to roster rows, unknown left out
    let c_row: i64 = db
        .read(|c| {
            Ok(c.query_row(
                "SELECT n FROM (SELECT puuid, row_number() OVER (ORDER BY player_id) AS n
                     FROM player_list WHERE period_days = 30) WHERE puuid = 'c'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    let mut expected = vec![a_row, c_row];
    expected.sort();
    let rows = http
        .get(format!(
            "{base}/api/plane/rows?period=30&puuids=c,a,unknown"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(rows.status(), 200);
    assert_eq!(rows.headers()["x-pinkward-data"].to_str().unwrap(), version);
    assert!(rows.headers()["content-type"]
        .to_str()
        .unwrap()
        .starts_with("application/json"));
    let rows_body: Value = serde_json::from_str(&rows.text().await.unwrap()).unwrap();
    assert_eq!(rows_body["rows"], json!(expected));

    let empty = http
        .get(format!("{base}/api/plane/rows?period=30&puuids="))
        .send()
        .await
        .unwrap();
    assert_eq!(empty.status(), 200);
    let empty_body: Value = serde_json::from_str(&empty.text().await.unwrap()).unwrap();
    assert_eq!(empty_body["rows"], json!([]));

    let too_many: String = (0..501)
        .map(|i| format!("p{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let bad_rows = http
        .get(format!("{base}/api/plane/rows?puuids={too_many}"))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_rows.status(), 400);
    let bad_rows_body: Value = serde_json::from_str(&bad_rows.text().await.unwrap()).unwrap();
    assert!(bad_rows_body["error"].as_str().unwrap().contains("500"));
}
