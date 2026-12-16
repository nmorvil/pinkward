//! The players page, its filters and sorting, and the champions played list.
use super::catalog::{
    built, catalog, default_rating, has_table, nonempty, period, placeholders, query_json, CATALOG,
};
use super::http::{span, BadRequest, SPANS};
use anyhow::Result;
use duckdb::{params_from_iter, Connection};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::time::Instant;

#[derive(Debug, Default, Deserialize)]
pub struct PeriodQuery {
    pub(super) period: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct PlayersQuery {
    pub(super) period: Option<String>,
    pub(super) role: Option<String>,
    pub(super) q: Option<String>,
    pub(super) tracked: Option<String>,
    pub(super) sort: Option<String>,
    pub(super) dir: Option<String>,
    pub(super) limit: Option<String>,
    pub(super) offset: Option<String>,
    pub(super) champion: Option<String>,
    pub(super) tier: Option<String>,
    pub(super) lp_min: Option<String>,
    pub(super) lp_max: Option<String>,
    /// Comma-separated puuids: only these players (a watchlist). Present but empty: no player.
    pub(super) ids: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ChampionsQuery {
    period: Option<String>,
    role: Option<String>,
}

const PAGE_MAX: usize = 500;
/// The most puuids `ids` takes: a watchlist, not a dump of the table.
const IDS_MAX: usize = 1000;

/// `GET /api/players`: one page of the players active in the period, with the percentiles of their
/// main role in that period.
pub fn players_page(conn: &Connection, q: &PlayersQuery) -> Result<Value> {
    if !built(conn)? || !has_table(conn, "player_list")? {
        return Ok(json!({ "total": 0, "players": [] }));
    }
    let per = period(conn, q.period.as_deref())?;
    // `player_list` holds, per period, the players with games in it, their columns, the percentiles and the ratings
    // of their main role: a page is a scan of one table.
    let mut join = String::new();
    let mut join_args: Vec<String> = vec![];
    let mut wheres = vec![format!("p.period_days = {}", per.days)];
    let mut where_args: Vec<String> = vec![];
    if let Some(role) = nonempty(&q.role) {
        wheres.push("p.main_role = ?".into());
        where_args.push(role.to_uppercase());
    }
    if let Some(text) = nonempty(&q.q) {
        wheres.push("contains(lower(p.riot_id), lower(?))".into());
        where_args.push(text.to_string());
    }
    if let Some(tiers) = nonempty(&q.tier) {
        wheres.push(tier_filter(tiers, &mut where_args)?);
    }
    for (name, v, op) in [("lp_min", &q.lp_min, ">="), ("lp_max", &q.lp_max, "<=")] {
        if let Some(s) = nonempty(v) {
            let n = s
                .parse::<i64>()
                .map_err(|_| BadRequest(format!("{name} must be a number, got {s:?}")))?;
            wheres.push(format!("p.league_points {op} CAST(? AS BIGINT)"));
            where_args.push(n.to_string());
        }
    }
    match nonempty(&q.tracked) {
        None => {}
        Some("true" | "1") => wheres.push("p.tracked".into()),
        Some("false" | "0") => wheres.push("NOT p.tracked".into()),
        Some(other) => {
            return Err(BadRequest(format!("tracked must be true or false, got {other:?}")).into())
        }
    }
    if let Some(ids) = &q.ids {
        let ids: Vec<&str> = ids
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if ids.len() > IDS_MAX {
            return Err(BadRequest(format!("ids takes at most {IDS_MAX} puuids")).into());
        }
        wheres.push(if ids.is_empty() {
            "false".into()
        } else {
            let list = (0..ids.len())
                .map(|_| "pw_player_id(?)")
                .collect::<Vec<_>>()
                .join(", ");
            where_args.extend(ids.iter().map(|s| (*s).to_string()));
            format!("p.player_id IN ({list})")
        });
    }
    let dir = match nonempty(&q.dir).map(str::to_lowercase).as_deref() {
        None | Some("desc") => "DESC",
        Some("asc") => "ASC",
        Some(other) => {
            return Err(BadRequest(format!("dir must be asc or desc, got {other:?}")).into())
        }
    };
    let cat = catalog(conn)?;
    let has_ratings = cat.tables.contains("player_rating") && cat.tables.contains("rating_catalog");
    // `player_list.ratings` follows the names of the ratings in alphabetical order.
    let mut rating_names: Vec<&String> = cat.ratings.iter().collect();
    rating_names.sort();
    let mut sort_rating = None;
    let mut sort = match nonempty(&q.sort) {
        None | Some("lp") => "p.league_points".to_string(),
        Some("games") => "p.games".to_string(),
        Some("winrate") => "p.winrate".to_string(),
        Some(sort) if sort.starts_with("rating:") => {
            let name = &sort["rating:".len()..];
            let Some(i) = rating_names
                .iter()
                .position(|r| *r == name)
                .filter(|_| has_ratings)
            else {
                return Err(BadRequest(format!("unknown rating {name:?} in sort")).into());
            };
            sort_rating = Some(name.to_string());
            format!("p.ratings[{}]", i + 1)
        }
        Some(metric) => {
            let Some(i) = cat.metrics.iter().position(|(m, _)| m == metric) else {
                return Err(BadRequest(format!("unknown sort {metric:?}")).into());
            };
            // `tenths` holds every percentile of the main role in tenths of a point (the percentile has one decimal,
            // so nothing is lost) in the order of the catalog, player-grain metrics included.
            format!("p.tenths[{}]", i + 1)
        }
    };
    let parse_n = |name: &str, v: &Option<String>, default: usize| -> Result<usize> {
        match nonempty(v) {
            None => Ok(default),
            Some(s) => s
                .parse::<usize>()
                .map_err(|_| BadRequest(format!("{name} must be a number, got {s:?}")).into()),
        }
    };
    // `champion`: only the players with a rating on it, best first. The rating is the one sorted on
    // (`rating:<name>`), else the default one; a player counts with the role they played it most in
    // (`role` limits that to one role).
    let mut champion_cols = String::new();
    if let Some(champion) = nonempty(&q.champion) {
        let rating = match &sort_rating {
            Some(r) => Some(r.clone()),
            None if has_ratings => default_rating(conn)?,
            None => None,
        };
        join_args.push(rating.as_deref().unwrap_or_default().to_string());
        join_args.push(champion.to_string());
        let role = nonempty(&q.role)
            .map(|r| {
                join_args.push(r.to_uppercase());
                " AND role = ?"
            })
            .unwrap_or_default();
        join.push_str(&format!(
            " JOIN (SELECT player_id, arg_max(score, games) AS champion_rating, max(games) AS champion_games, arg_max(role, games) AS champion_role FROM player_rating
               WHERE rating = ? AND period_days = {} AND lower(champion) = lower(?){role} GROUP BY player_id) cr ON cr.player_id = p.player_id",
            per.days
        ));
        champion_cols = ", cr.champion_rating, cr.champion_games, cr.champion_role".into();
        if nonempty(&q.sort).is_none() || sort_rating.is_some() {
            sort = "cr.champion_rating".into();
        }
    }
    let limit = parse_n("limit", &q.limit, 50)?.min(PAGE_MAX);
    let offset = parse_n("offset", &q.offset, 0)?;
    let from = format!("FROM player_list p {join} WHERE {}", wheres.join(" AND "));
    let mut args = join_args;
    args.extend(where_args);
    // The page and the total do not wait for each other. A window counting the rows next to the page carried every
    // matching row to the end of the query: 40 ms at 1,000,000 games, against 2 for the count alone.
    let page_sql = format!(
        "SELECT p.player_id, p.puuid, p.riot_id, p.main_role, p.tier, p.rank, p.league_points, p.games, p.winrate, p.tracked{champion_cols},
             p.tenths AS pc_tenths, p.ratings AS pc_ratings
         {from} ORDER BY {sort} {dir} NULLS LAST, p.riot_id LIMIT {limit} OFFSET {offset}"
    );
    let count_sql = format!("SELECT count(*) {from}");
    let (mut page, total) = alongside(
        conn,
        |conn| query_json(conn, &page_sql, &args),
        |conn| {
            let t = Instant::now();
            let n: i64 = conn.query_row(&count_sql, params_from_iter(args.iter()), |r| r.get(0))?;
            span("count", t);
            Ok(n)
        },
    )?;
    let names: Vec<&String> = cat.metrics.iter().map(|(m, _)| m).collect();
    for p in &mut page {
        let Some(o) = p.as_object_mut() else {
            continue;
        };
        // the key of the tables, not of the API: players are named by their puuid
        o.remove("player_id");
        let tenths = o.remove("pc_tenths").unwrap_or(Value::Null);
        let percentiles: Map<String, Value> = tenths
            .as_array()
            .into_iter()
            .flatten()
            .zip(&names)
            .filter_map(|(t, name)| Some(((*name).clone(), json!(t.as_f64()? / 10.0))))
            .collect();
        let scores = o.remove("pc_ratings").unwrap_or(Value::Null);
        let ratings: Map<String, Value> = if has_ratings {
            scores
                .as_array()
                .into_iter()
                .flatten()
                .zip(&rating_names)
                .filter(|(s, _)| !s.is_null())
                .map(|(s, name)| ((*name).clone(), s.clone()))
                .collect()
        } else {
            Map::new()
        };
        o.insert("percentiles".into(), Value::Object(percentiles));
        o.insert("ratings".into(), Value::Object(ratings));
    }
    Ok(json!({ "total": total, "players": page }))
}

/// `tier=MASTER,DIAMOND_I`: the players whose latest rank is one of the tiers, or one of the divisions of a tier
/// (`<TIER>_<DIVISION>`). Names are Riot's, upper-cased; nothing here knows which tiers exist.
fn tier_filter(list: &str, args: &mut Vec<String>) -> Result<String> {
    let word = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphabetic());
    let mut tiers: Vec<String> = vec![];
    let mut divisions: Vec<(String, String)> = vec![];
    for item in list.split(',') {
        let item = item.trim().to_uppercase();
        if item.is_empty() {
            continue;
        }
        if let Some((tier, division)) = item.split_once('_') {
            if !(word(tier) && word(division)) {
                return Err(BadRequest(format!(
                    "unknown tier {item:?}, expected TIER or TIER_DIVISION"
                ))
                .into());
            }
            divisions.push((tier.to_string(), division.to_string()));
        } else if word(&item) {
            tiers.push(item);
        } else {
            return Err(BadRequest(format!(
                "unknown tier {item:?}, expected TIER or TIER_DIVISION"
            ))
            .into());
        }
    }
    if tiers.is_empty() && divisions.is_empty() {
        return Err(BadRequest("tier is empty".into()).into());
    }
    let mut any = vec![];
    if !tiers.is_empty() {
        let list = placeholders(tiers.len());
        args.extend(tiers);
        any.push(format!("p.tier IN ({list})"));
    }
    if !divisions.is_empty() {
        let list = (0..divisions.len())
            .map(|_| "(?, ?)")
            .collect::<Vec<_>>()
            .join(", ");
        for (tier, division) in divisions {
            args.push(tier);
            args.push(division);
        }
        any.push(format!("(p.tier, p.rank) IN ({list})"));
    }
    Ok(format!("({})", any.join(" OR ")))
}

/// `GET /api/champions`: the champions played in the period (and role), with their number of games, most played
/// first: the choices of the scouting's champion filter.
pub fn champions_played(conn: &Connection, q: &ChampionsQuery) -> Result<Value> {
    if !has_table(conn, "player_games")? {
        return Ok(json!([]));
    }
    let per = period(conn, q.period.as_deref())?;
    let mut args = vec![];
    let role = match nonempty(&q.role) {
        Some(r) => {
            args.push(r.to_uppercase());
            " AND role = ?"
        }
        None => "",
    };
    Ok(Value::Array(query_json(
        conn,
        &format!(
            "SELECT champion_id, any_value(champion_name) AS champion_name, count(*) AS games
             FROM player_games WHERE {}{role} GROUP BY champion_id ORDER BY games DESC, champion_name",
            per.since("game_start")
        ),
        &args,
    )?))
}

/// Runs `heavy` on a clone of the connection while `light` runs on this one, and returns both once they are done.
fn alongside<L, H: Send>(
    conn: &Connection,
    light: impl FnOnce(&Connection) -> Result<L>,
    heavy: impl FnOnce(&Connection) -> Result<H> + Send,
) -> Result<(L, H)> {
    let cat = catalog(conn)?;
    let other = crate::db::reader(conn)?;
    std::thread::scope(|s| {
        let h = s.spawn(move || {
            CATALOG.with(|k| *k.borrow_mut() = Some(cat));
            SPANS.with(|s| s.borrow_mut().clear());
            let out = heavy(&other);
            (out, SPANS.with(|s| std::mem::take(&mut *s.borrow_mut())))
        });
        let l = light(conn);
        let (out, spans) = h
            .join()
            .map_err(|_| anyhow::anyhow!("a query thread panicked"))?;
        SPANS.with(|s| s.borrow_mut().extend(spans));
        Ok((l?, out?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::metrics::fixture;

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

    #[test]
    fn players_by_period_filter_sort_and_page() {
        let db = fixture::db();
        // default: longest period, by league points
        let all = page(&db, "");
        assert_eq!(all["total"], 3);
        assert_eq!(names(&all), ["b", "a", "c"]);
        assert_eq!(all["players"][1]["percentiles"]["m"], 50.0);
        assert_eq!(all["players"][1]["games"], 3);
        assert_eq!(all["players"][1]["tracked"], true);
        assert_eq!(all["players"][0]["tracked"], false);
        // c played only 15+ days ago: absent from 7 days, and the percentiles are those of the period
        let week = page(&db, "period=7");
        assert_eq!(week["total"], 2);
        assert_eq!(names(&week), ["b", "a"]);
        assert_eq!(week["players"][1]["percentiles"]["m"], 75.0);
        assert_eq!(week["players"][0]["games"], 2);
        // player-grain percentiles come from the longest period
        assert_eq!(week["players"][0]["percentiles"]["p"], 75.0);
        // sorts, direction
        assert_eq!(names(&page(&db, "sort=m")), ["b", "a", "c"]);
        assert_eq!(names(&page(&db, "sort=m&dir=asc")), ["c", "a", "b"]);
        assert_eq!(names(&page(&db, "sort=games&dir=asc&period=7")), ["b", "a"]);
        assert_eq!(names(&page(&db, "sort=winrate")).len(), 3);
        assert_eq!(names(&page(&db, "sort=p&period=7")), ["b", "a"]);
        // filters
        assert_eq!(names(&page(&db, "tracked=true")), ["a"]);
        assert_eq!(names(&page(&db, "tracked=false")), ["b", "c"]);
        assert_eq!(names(&page(&db, "ids=c,a,unknown")), ["a", "c"]);
        assert_eq!(names(&page(&db, "ids=c&period=7")).len(), 0);
        assert_eq!(
            page(&db, "ids=")["total"],
            0,
            "an empty watchlist is no player"
        );
        assert_eq!(
            names(&page(&db, "q=B%23")).len(),
            0,
            "no url decoding here: literal text"
        );
        assert_eq!(names(&page(&db, "q=c")), ["c"]);
        assert_eq!(names(&page(&db, "role=jungle")).len(), 3);
        assert_eq!(page(&db, "role=TOP")["total"], 0);
        // pagination: total ignores the page
        let p = page(&db, "limit=1&offset=1");
        assert_eq!((p["total"].as_i64(), names(&p)), (Some(3), vec!["a"]));
        assert_eq!(names(&page(&db, "limit=2&offset=2")), ["c"]);
        assert_eq!(
            page(&db, "offset=9")["players"].as_array().unwrap().len(),
            0
        );
        // errors are the client's
        let bad = |q: &str| {
            let q = serde_urlencoded_like(q);
            db.read(|c| players_page(c, &q))
                .unwrap_err()
                .downcast_ref::<BadRequest>()
                .is_some()
        };
        assert!(
            bad("period=5")
                && bad("sort=nothing")
                && bad("dir=up")
                && bad("limit=x")
                && bad("tracked=maybe")
                && bad("tier=MASTER'")
                && bad("tier=DIAMOND_")
                && bad("tier=,")
                && bad("lp_min=lots")
        );
    }

    #[test]
    fn players_by_rank_and_league_points() {
        let db = fixture::db();
        // a: MASTER I 500, b: CHALLENGER I 800, c: MASTER I 100
        assert_eq!(names(&page(&db, "tier=master")), ["a", "c"]);
        assert_eq!(names(&page(&db, "tier=CHALLENGER,MASTER")), ["b", "a", "c"]);
        assert_eq!(names(&page(&db, "tier=MASTER_I")), ["a", "c"]);
        assert_eq!(page(&db, "tier=MASTER_II")["total"], 0);
        assert_eq!(
            names(&page(&db, "tier=CHALLENGER,MASTER_I")),
            ["b", "a", "c"]
        );
        assert_eq!(names(&page(&db, "lp_min=500")), ["b", "a"]);
        assert_eq!(names(&page(&db, "lp_max=500")), ["a", "c"]);
        assert_eq!(names(&page(&db, "lp_min=200&lp_max=600")), ["a"]);
        assert_eq!(names(&page(&db, "tier=MASTER&lp_min=200")), ["a"]);
        // with the other filters and a sort
        assert_eq!(names(&page(&db, "tier=MASTER&sort=m&dir=asc")), ["c", "a"]);
        assert_eq!(names(&page(&db, "tier=MASTER&period=7")), ["a"]);
    }

    #[test]
    fn champions_played_by_period_and_role() {
        let db = fixture::db();
        let list = |period: &str, role: &str| {
            let opt = |s: &str| (!s.is_empty()).then(|| s.to_string());
            let q = ChampionsQuery {
                period: opt(period),
                role: opt(role),
            };
            db.read(|c| champions_played(c, &q)).unwrap()
        };
        assert_eq!(
            list("", ""),
            json!([
                { "champion_id": 1, "champion_name": "Nidalee", "games": 6 },
                { "champion_id": 2, "champion_name": "Lee Sin", "games": 2 }
            ])
        );
        // the 7 days leave out the games of 20 and 21 days ago
        assert_eq!(list("7", "")[0]["games"], 4);
        assert_eq!(list("7", "")[1]["games"], 1);
        assert_eq!(list("", "jungle").as_array().unwrap().len(), 2);
        assert_eq!(list("", "TOP"), json!([]));
    }
}
