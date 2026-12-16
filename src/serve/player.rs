//! A player's sheet: roles, champions, recent games, metrics and ratings, queried in parallel.
use super::catalog::{
    built, catalog, has_table, nonempty, period, placeholders, query_json, Catalog, CATALOG,
};
use super::http::SPANS;
use super::profile::{champion_metrics, champion_sliced_metrics, champions_of};
use super::Period;
use anyhow::Result;
use duckdb::{params, Connection};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Debug, Default, Deserialize)]
pub struct DetailQuery {
    pub(super) period: Option<String>,
    pub(super) role: Option<String>,
    pub(super) champion: Option<String>,
}

/// Default view of a player (longest period, main role), kept for callers that need no query.
#[cfg(test)]
pub fn player_detail(conn: &Connection, puuid: &str) -> Result<Option<Value>> {
    player_detail_with(conn, puuid, &DetailQuery::default())
}

/// `GET /api/players/{puuid}`: the player, the roles and champions they played in the period, and
/// their metrics for one role (default: the main role of the period), optionally on one champion.
/// With a champion, averages come from that champion's games only; percentiles are still ranked
/// against the role's reference of the period (`metric_reference`). Player-grain metrics cannot be
/// sliced: they are left out then, and come from the longest period otherwise.
pub fn player_detail_with(
    conn: &Connection,
    puuid: &str,
    q: &DetailQuery,
) -> Result<Option<Value>> {
    if !has_table(conn, "players")? {
        return Ok(None);
    }
    if !built(conn)? {
        let Some(Value::Object(mut player)) = query_json(
            conn,
            "SELECT * FROM players WHERE puuid = ?",
            &[puuid.to_string()],
        )?
        .into_iter()
        .next() else {
            return Ok(None);
        };
        player.remove("player_id");
        player.insert("roles".into(), json!([]));
        player.insert("champions".into(), json!([]));
        player.insert("metrics".into(), json!([]));
        player.insert("recent_games".into(), json!([]));
        return Ok(Some(Value::Object(player)));
    }
    let per = period(conn, q.period.as_deref())?;
    let (id, db_role): (i64, Option<String>) = conn.query_row(
        "SELECT pw_player_id(?), (SELECT main_role FROM player_period WHERE player_id = pw_player_id(?) AND period_days = ?)",
        params![puuid, puuid, per.days],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let role = match nonempty(&q.role) {
        Some(r) => Some(r.to_uppercase()),
        None => db_role,
    };
    let champion = nonempty(&q.champion);
    // Independent reads on their own connections: the player row, the roles, champions and latest
    // games, the metrics, the ratings and the champion aggregates all run at the same time.
    let cat = catalog(conn)?;
    let has_ratings = has_table(conn, "player_rating")?;
    let (r_player, r_roles, r_champs, r_games, r_metrics, r_ratings, r_heavy) = {
        let puuid_p = puuid.to_string();
        let days_p = per.days;
        let role_champs = role.clone();
        let role_g = role.clone();
        let role_m = role.clone();
        let role_r = role.clone();
        let role_h = role.clone();
        let champ_g = champion.map(str::to_string);
        let champ_m = champion.map(str::to_string);
        let champ_h = champion.map(str::to_string);
        let h_player = worker(cat.clone(), crate::db::reader(conn)?, move |c| {
            Ok(query_json(
                c,
                &format!(
                    // by the key (an integer): the puuid, a long string, was compared on every player (30 ms at
                    // 1,000,000 games); the puuid still has to match
                    "SELECT p.*, pp.games AS pp_games, pp.winrate AS pp_winrate, pp.main_role AS pp_main_role
                     FROM players p LEFT JOIN player_period pp ON pp.player_id = p.player_id AND pp.period_days = {days_p}
                     WHERE p.player_id = {id} AND p.puuid = ?"
                ),
                &[puuid_p],
            )?
            .into_iter()
            .next())
        });
        let h_roles = worker(cat.clone(), crate::db::reader(conn)?, move |c| {
            player_roles(c, id, per)
        });
        let h_champs = worker(cat.clone(), crate::db::reader(conn)?, move |c| {
            champions_of(c, id, per, role_champs.as_deref())
        });
        let h_games = worker(cat.clone(), crate::db::reader(conn)?, move |c| {
            player_recent(c, id, per, role_g.as_deref(), champ_g.as_deref())
        });
        let h_metrics = worker(cat.clone(), crate::db::reader(conn)?, move |c| {
            match (role_m.as_deref(), champ_m.as_deref()) {
                (Some(role), None) => player_metrics(c, id, role, per),
                _ => Ok(vec![]),
            }
        });
        let h_ratings = worker(cat.clone(), crate::db::reader(conn)?, move |c| {
            match (role_r.as_deref(), has_ratings) {
                (Some(role), true) => player_ratings(c, id, role, per),
                _ => Ok(vec![]),
            }
        });
        let h_heavy = worker(cat, crate::db::reader(conn)?, move |c| {
            match (role_h.as_deref(), champ_h.as_deref()) {
                (Some(role), None) => champion_metrics(c, id, role, per),
                (Some(role), Some(champion)) => champion_sliced_metrics(c, id, role, champion, per),
                _ => Ok(vec![]),
            }
        });
        (
            join_worker(h_player),
            join_worker(h_roles),
            join_worker(h_champs),
            join_worker(h_games),
            join_worker(h_metrics),
            join_worker(h_ratings),
            join_worker(h_heavy),
        )
    };
    let (player_row, spans) = r_player?;
    SPANS.with(|s| s.borrow_mut().extend(spans));
    let (roles, spans) = r_roles?;
    SPANS.with(|s| s.borrow_mut().extend(spans));
    let (champion_list, spans) = r_champs?;
    SPANS.with(|s| s.borrow_mut().extend(spans));
    let (games, spans) = r_games?;
    SPANS.with(|s| s.borrow_mut().extend(spans));
    let (mut metrics, spans) = r_metrics?;
    SPANS.with(|s| s.borrow_mut().extend(spans));
    let (ratings, spans) = r_ratings?;
    SPANS.with(|s| s.borrow_mut().extend(spans));
    let (heavy, spans) = r_heavy?;
    SPANS.with(|s| s.borrow_mut().extend(spans));
    let Some(Value::Object(mut player)) = player_row else {
        return Ok(None);
    };
    // The puuid is translated once: every table below is keyed by player_id.
    player.remove("player_id");
    let pp_games = player.remove("pp_games").unwrap_or(Value::Null);
    let pp_winrate = player.remove("pp_winrate").unwrap_or(Value::Null);
    let pp_main_role = player.remove("pp_main_role").unwrap_or(Value::Null);
    if pp_games.is_null() {
        player.insert("games".into(), json!(0));
        player.insert("winrate".into(), Value::Null);
        player.insert("main_role".into(), Value::Null);
    } else {
        player.insert("games".into(), pp_games);
        player.insert("winrate".into(), pp_winrate);
        player.insert("main_role".into(), pp_main_role);
    }
    let mut champion_metrics = vec![];
    if champion.is_some() {
        metrics = heavy;
    } else {
        champion_metrics = heavy;
    }
    player.insert("ratings".into(), Value::Array(ratings));
    player.insert("champion_metrics".into(), Value::Array(champion_metrics));
    player.insert("period_days".into(), json!(per.days));
    player.insert("role".into(), json!(role));
    player.insert("champion".into(), json!(champion));
    player.insert("roles".into(), Value::Array(roles));
    player.insert("champions".into(), champion_list);
    player.insert("metrics".into(), Value::Array(metrics));
    player.insert("recent_games".into(), Value::Array(games));
    Ok(Some(Value::Object(player)))
}

type QueryJob<T> = std::thread::JoinHandle<Result<(T, Vec<(String, f64)>)>>;

/// A job running on its own reader connection, with the schema and its SQL timings kept per thread.
fn worker<T: Send + 'static>(
    cat: Arc<Catalog>,
    conn: Connection,
    f: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
) -> QueryJob<T> {
    std::thread::spawn(move || {
        CATALOG.with(|k| *k.borrow_mut() = Some(cat));
        SPANS.with(|s| s.borrow_mut().clear());
        let out = f(&conn);
        let spans = SPANS.with(|s| std::mem::take(&mut *s.borrow_mut()));
        Ok((out?, spans))
    })
}

fn join_worker<T>(h: QueryJob<T>) -> Result<(T, Vec<(String, f64)>)> {
    h.join()
        .map_err(|_| anyhow::anyhow!("a query thread panicked"))?
}

/// The player's metrics for the sheet's role and the period (player-grain metrics: the longest period).
fn player_metrics(conn: &Connection, id: i64, role: &str, per: Period) -> Result<Vec<Value>> {
    let cat = catalog(conn)?;
    let names = placeholders(cat.metrics.len());
    let mut args: Vec<String> = cat.metrics.iter().map(|(m, _)| m.clone()).collect();
    args.push(role.to_string());
    let player_metrics: Vec<String> = cat
        .metrics
        .iter()
        .filter(|(_, player_grain)| *player_grain)
        .map(|(m, _)| m.clone())
        .collect();
    let period = if per.days == per.longest || player_metrics.is_empty() {
        format!("mp.period_days = {}", per.days)
    } else {
        let ph = placeholders(player_metrics.len());
        args.extend(player_metrics.iter().cloned());
        args.extend(player_metrics.iter().cloned());
        format!(
            "((mp.period_days = {} AND mp.metric NOT IN ({ph})) OR (mp.period_days = {} AND mp.metric IN ({ph})))",
            per.days, per.longest
        )
    };
    query_json(
        conn,
        &format!(
            // The percentiles move with every lot for everybody: they are stored packed in
            // `player_percentiles` (tenths, in the order of the catalog), not in `metric_player`.
            "SELECT mp.metric, mp.role, mp.period_days, mp.games, mp.avg_value, mp.stddev,
                 pc.tenths[list_position([{names}], mp.metric)] / 10 AS percentile, coalesce(r.total, 0) AS reference_players
             FROM metric_player mp
             LEFT JOIN player_percentiles pc ON pc.player_id = mp.player_id AND pc.role = mp.role AND pc.period_days = {days}
             LEFT JOIN metric_reference r ON r.metric = mp.metric AND r.role = mp.role AND r.period_days = mp.period_days
                 AND r.score = '-infinity'::DOUBLE
             WHERE mp.player_id = {id} AND mp.role = ? AND {period}
             ORDER BY mp.metric",
            days = per.days
        ),
        &args,
    )
}

/// Every rating of the role in the period: all champions (champion null) first, then each champion.
fn player_ratings(conn: &Connection, id: i64, role: &str, per: Period) -> Result<Vec<Value>> {
    query_json(
        conn,
        &format!(
            "SELECT rating, champion, games, score, coverage FROM player_rating
             WHERE player_id = {id} AND role = ? AND period_days = {} ORDER BY rating, champion NULLS FIRST",
            per.days
        ),
        &[role.to_string()],
    )
}

/// The player's games per role in the period, most played first.
fn player_roles(conn: &Connection, id: i64, per: Period) -> Result<Vec<Value>> {
    query_json(
        conn,
        &format!(
            "SELECT role, count(*) AS games FROM player_games WHERE player_id = {id} AND role IS NOT NULL AND {} GROUP BY role ORDER BY games DESC, role",
            per.since("game_start")
        ),
        &[],
    )
}

/// The latest games of the period, restricted to the sheet's role and champion when given.
fn player_recent(
    conn: &Connection,
    id: i64,
    per: Period,
    role: Option<&str>,
    champion: Option<&str>,
) -> Result<Vec<Value>> {
    let mut args = vec![];
    let mut recent = vec![format!("g.player_id = {id}"), per.since("g.game_start")];
    if let Some(r) = role {
        recent.push("g.role = ?".into());
        args.push(r.to_string());
    }
    if let Some(c) = champion {
        recent.push("lower(g.champion_name) = lower(?)".into());
        args.push(c.to_string());
    }
    let (lp_join, lp_col) = if has_table(conn, "prof_lp_games")? {
        (
            "LEFT JOIN prof_lp_games l ON l.player_id = g.player_id AND l.match_key = g.match_key",
            "l.lp_delta",
        )
    } else {
        ("", "NULL")
    };
    query_json(
        conn,
        &format!(
            "SELECT g.match_id, g.game_start, g.champion_name, g.champion_id, g.role, g.kills, g.deaths,
                 g.assists, g.win, {lp_col} AS lp_delta
             FROM player_games g {lp_join} WHERE {} ORDER BY g.game_start DESC LIMIT 20",
            recent.join(" AND ")
        ),
        &args,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::metrics::fixture;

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

    fn metric<'a>(d: &'a Value, name: &str) -> &'a Value {
        d["metrics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["metric"] == name)
            .unwrap()
    }

    #[test]
    fn detail_by_period_and_champion() {
        let db = fixture::db();
        let d = detail(&db, "", "", "");
        assert_eq!(d["role"], "JUNGLE");
        assert_eq!(d["roles"][0]["games"], 3);
        assert_eq!(d["champions"][0]["champion_name"], "Nidalee");
        assert_eq!(d["champions"][0]["games"], 2);
        assert_eq!(d["recent_games"].as_array().unwrap().len(), 3);
        assert_eq!(metric(&d, "m")["percentile"], 50.0);
        assert_eq!(metric(&d, "m")["reference_players"], 3);
        // same player, the 7 days: the reference shrinks to the players active in them
        let w = detail(&db, "7", "", "");
        assert_eq!(metric(&w, "m")["percentile"], 75.0);
        assert_eq!(metric(&w, "m")["reference_players"], 2);
        assert_eq!(
            metric(&w, "p")["period_days"],
            30,
            "player-grain metrics come from the longest period"
        );
        // champion filter: Nidalee only (values 10 and 20), ranked in the role's reference (6, 23.3, 34.7)
        let n = detail(&db, "", "JUNGLE", "nidalee");
        let m = metric(&n, "m");
        assert_eq!(
            (
                m["games"].as_i64(),
                m["avg_value"].as_f64(),
                m["stddev"].as_f64()
            ),
            (Some(2), Some(15.0), Some(5.0))
        );
        assert_eq!(m["percentile"], 33.3);
        assert_eq!(m["reference_players"], 3);
        assert_eq!(metric(&n, "l")["percentile"], 66.7);
        assert!(
            n["metrics"]
                .as_array()
                .unwrap()
                .iter()
                .all(|m| m["metric"] != "p"),
            "no per-game value to slice"
        );
        assert_eq!(n["recent_games"].as_array().unwrap().len(), 2);
        // a champion played once, above every reference score
        let l = detail(&db, "", "JUNGLE", "Lee Sin");
        assert_eq!(metric(&l, "m")["avg_value"], 40.0);
        assert_eq!(metric(&l, "m")["percentile"], 100.0);
        // a champion never played
        assert_eq!(detail(&db, "", "JUNGLE", "Zed")["metrics"], json!([]));
        // a role never played
        assert_eq!(detail(&db, "", "TOP", "")["metrics"], json!([]));
        // 7 days, champion filter, reference of the 7 days (2 players)
        let wn = detail(&db, "7", "JUNGLE", "Nidalee");
        assert_eq!(metric(&wn, "m")["reference_players"], 2);
        assert_eq!(metric(&wn, "m")["percentile"], 50.0);
        assert!(db
            .read(|c| player_detail_with(c, "nobody", &DetailQuery::default()))
            .unwrap()
            .is_none());
    }

    #[test]
    fn recent_games_follow_the_role_of_the_sheet() {
        let db = fixture::db();
        db.write(|c| {
            c.execute_batch(
                "INSERT INTO player_games SELECT player_id, pw_match_key('EUW1_9'), puuid, 'EUW1_9', team_id, game_start, champion_id, champion_name, 'TOP', win, kills, deaths, assists, riot_id FROM player_games WHERE puuid = 'a' AND match_id = 'EUW1_1'",
            )?;
            Ok(())
        })
        .unwrap();
        // main role (JUNGLE, 3 games): the TOP game is not on the sheet
        let d = detail(&db, "", "", "");
        assert_eq!(d["role"], "JUNGLE");
        let games = d["recent_games"].as_array().unwrap();
        assert_eq!(games.len(), 3);
        assert!(games.iter().all(|g| g["role"] == "JUNGLE"));
        let t = detail(&db, "", "top", "");
        assert_eq!(t["recent_games"].as_array().unwrap().len(), 1);
        assert_eq!(t["recent_games"][0]["role"], "TOP");
    }
}
