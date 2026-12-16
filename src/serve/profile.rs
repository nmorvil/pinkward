//! Champion metric sheets, duos, rank history and the legacy player list.
use super::catalog::{catalog, has_table, placeholders, query_json};
use super::Period;
use crate::metrics::PERCENTILE_SQL;
use anyhow::Result;
use duckdb::Connection;
use serde_json::{json, Value};

/// A `metric IN (...)` condition for the metrics in `list`, or `false` when it is empty.
fn metric_list_in(column: &str, list: &[String], args: &mut Vec<String>) -> String {
    if list.is_empty() {
        return "false".to_string();
    }
    args.extend(list.iter().cloned());
    format!("{column} IN ({})", placeholders(list.len()))
}

/// A champion's own averages on the role's metrics, ranked in the role's reference of the period.
pub(super) fn champion_sliced_metrics(
    conn: &Connection,
    id: i64,
    role: &str,
    champion: &str,
    per: Period,
) -> Result<Vec<Value>> {
    let args = vec![
        role.to_string(),
        role.to_string(),
        champion.to_string(),
        role.to_string(),
        role.to_string(),
    ];
    query_json(
        conn,
        &format!(
            "WITH mv AS MATERIALIZED (
                 SELECT match_key, metric, value FROM metric_values
                 WHERE player_id = {id} AND role = ?
             ),
             g AS (
                 SELECT match_key FROM player_games
                 WHERE player_id = {id} AND role = ? AND lower(champion_name) = lower(?) AND {since}
             ),
             a AS (
                 SELECT mv.metric, count(*) AS games, avg(mv.value) AS avg_value, coalesce(stddev_pop(mv.value), 0) AS stddev,
                     {score} AS score
                 FROM mv JOIN g USING (match_key) JOIN metric_catalog c USING (metric)
                 GROUP BY mv.metric, c.direction
             )
             SELECT a.metric, ? AS role, {days} AS period_days, a.games, a.avg_value, a.stddev,
                 {PERCENTILE_SQL} AS percentile, coalesce(r.total, 0) AS reference_players
             FROM a ASOF LEFT JOIN (
                 SELECT metric, score, below, equal, total FROM metric_reference
                 WHERE role = ? AND period_days = {days}
             ) r
                 ON a.metric = r.metric AND a.score >= r.score
             ORDER BY a.metric",
            since = per.since("game_start"),
            days = per.days,
            score = crate::metrics::score_sql("c.direction", "avg(mv.value)")
        ),
        &args,
    )
}

/// The `featured` metrics of every champion the player played in the role and period at least
/// `rating_min_games` times: `[ { champion, games, metrics: { metric: percentile } } ]`, most played
/// first. Averages on the champion's games are ranked in the role's reference with one `ASOF JOIN`,
/// like the champion filter and the champion ratings do.
pub(super) fn champion_metrics(
    conn: &Connection,
    id: i64,
    role: &str,
    per: Period,
) -> Result<Vec<Value>> {
    if !has_table(conn, "player_champion_metric")? || !has_table(conn, "metric_reference")? {
        return Ok(vec![]);
    }
    let cat = catalog(conn)?;
    // Ranked by the ratings stage: a lookup.
    let rows = if cat.tables.contains("player_champion_percentiles") {
        query_json(
            conn,
            &format!(
                "SELECT champion, games, metric, percentile FROM player_champion_percentiles
                 WHERE player_id = {id} AND role = ? AND period_days = {} AND games >= {}
                 ORDER BY games DESC, champion, metric",
                per.days, cat.rating_min_games
            ),
            &[role.to_string()],
        )?
    } else {
        champion_metrics_ranked(conn, id, role, per)?
    };
    let mut out: Vec<Value> = vec![];
    for r in rows {
        if out.last().is_none_or(|l| l["champion"] != r["champion"]) {
            out.push(json!({ "champion": r["champion"], "games": r["games"], "metrics": {} }));
        }
        if let (Some(metric), false) = (r["metric"].as_str(), r["percentile"].is_null()) {
            out.last_mut().unwrap()["metrics"][metric] = r["percentile"].clone();
        }
    }
    Ok(out)
}

/// `champion_metrics` without the ratings stage: the averages ranked here.
fn champion_metrics_ranked(
    conn: &Connection,
    id: i64,
    role: &str,
    per: Period,
) -> Result<Vec<Value>> {
    let cat = catalog(conn)?;
    let min_games = cat.rating_min_games;
    let mut args = vec![role.to_string()];
    let featured_p = metric_list_in("p.metric", &cat.featured, &mut args);
    args.push(role.to_string());
    let featured = metric_list_in("metric", &cat.featured, &mut args);
    query_json(
        conn,
        &format!(
            "WITH a AS (
                 SELECT p.champion, p.games, p.metric,
                     {score} AS score
                 FROM player_champion_metric p JOIN metric_catalog c USING (metric)
                 WHERE p.player_id = {id} AND p.role = ? AND p.period_days = {days}
                   AND p.games >= {min_games} AND {featured_p}
             )
             SELECT a.champion, a.games, a.metric, {PERCENTILE_SQL} AS percentile
             FROM a ASOF LEFT JOIN (
                 SELECT metric, score, below, equal, total FROM metric_reference
                 WHERE role = ? AND period_days = {days} AND {featured}
             ) r
                 ON a.metric = r.metric AND a.score >= r.score
             ORDER BY a.games DESC, a.champion, a.metric",
            days = per.days,
            score = crate::metrics::score_sql("c.direction", "p.avg_value")
        ),
        &args,
    )
}

/// The key of a player in the tables (`players.player_id`), from the puuid the API names them by.
fn player_id(conn: &Connection, puuid: &str) -> Result<i64> {
    Ok(conn.query_row("SELECT pw_player_id(?)", [puuid], |r| r.get(0))?)
}

/// Games, win rate and average KDA per champion played by the player in the period (and role).
pub fn champions(conn: &Connection, puuid: &str, per: Period, role: Option<&str>) -> Result<Value> {
    champions_of(conn, player_id(conn, puuid)?, per, role)
}

pub(super) fn champions_of(
    conn: &Connection,
    id: i64,
    per: Period,
    role: Option<&str>,
) -> Result<Value> {
    if !has_table(conn, "player_games")? {
        return Ok(json!([]));
    }
    let mut args = vec![];
    let mut wheres = vec![format!("player_id = {id}"), per.since("game_start")];
    if let Some(r) = role {
        wheres.push("role = ?".into());
        args.push(r.to_string());
    }
    Ok(Value::Array(query_json(
        conn,
        &format!(
            "SELECT champion_id, any_value(champion_name) AS champion_name, count(*) AS games,
                 avg(win::INTEGER) AS winrate, avg(kills) AS kills, avg(deaths) AS deaths, avg(assists) AS assists,
                 (sum(kills) + sum(assists)) / greatest(sum(deaths), 1) AS kda
             FROM player_games WHERE {}
             GROUP BY champion_id ORDER BY games DESC, champion_name",
            wheres.join(" AND ")
        ),
        &args,
    )?))
}

/// Teammates met at least 3 times in the period, with the win rate when together.
pub fn duos(conn: &Connection, puuid: &str, per: Period) -> Result<Value> {
    if !has_table(conn, "player_games")? {
        return Ok(json!([]));
    }
    let id = player_id(conn, puuid)?;
    Ok(Value::Array(query_json(
        conn,
        &format!(
            "WITH mine AS (
                 SELECT match_key, team_id, win FROM player_games WHERE player_id = {id} AND {}
             )
             SELECT any_value(b.puuid) AS puuid, arg_max(b.riot_id, b.game_start) AS riot_id, count(*) AS games, avg(a.win::INTEGER) AS winrate
             FROM mine a
             JOIN player_games b ON b.match_key = a.match_key AND b.team_id = a.team_id AND b.player_id <> {id}
             GROUP BY b.player_id HAVING count(*) >= 3
             ORDER BY games DESC, riot_id",
            per.since("game_start"),
        ),
        &[],
    )?))
}

/// The states of the ranked solo entry still seen in the period (the first one may start before it), oldest first.
pub fn rank_history(conn: &Connection, puuid: &str, per: Period) -> Result<Value> {
    if !has_table(conn, "prof_rank_history")? {
        return Ok(json!([]));
    }
    Ok(Value::Array(query_json(
        conn,
        &format!(
            "SELECT collected_at, seen_until, queue_type, tier, rank, league_points, ladder, wins, losses
             FROM prof_rank_history WHERE player_id = {} AND {} ORDER BY collected_at",
            player_id(conn, puuid)?,
            per.since("seen_until")
        ),
        &[],
    )?))
}

/// Every player with the metrics of their main role, longest period (legacy shape, for the engine test).
#[cfg(test)]
pub fn list_players(conn: &Connection) -> Result<Value> {
    if !has_table(conn, "players")? {
        return Ok(json!([]));
    }
    let metrics = if has_table(conn, "metric_player")? {
        "(SELECT json_group_object(mp.metric, json_object('avg', mp.avg_value, 'stddev', mp.stddev,
              'percentile', (SELECT pc.tenths[list_position((SELECT list(metric ORDER BY metric) FROM metric_catalog), mp.metric)] / 10
                             FROM player_percentiles pc WHERE pc.player_id = mp.player_id AND pc.role = mp.role AND pc.period_days = mp.period_days),
              'games', mp.games))
          FROM metric_player mp WHERE mp.player_id = p.player_id AND mp.role IS NOT DISTINCT FROM p.main_role
            AND mp.period_days = (SELECT max(period_days) FROM metric_periods))"
    } else {
        "NULL"
    };
    Ok(Value::Array(query_json(
        conn,
        &format!("SELECT p.*, coalesce({metrics}, '{{}}'::JSON) AS metrics FROM players p ORDER BY p.games DESC, p.riot_id"),
        &[],
    )?))
}

#[cfg(test)]
mod tests {
    use super::super::catalog::period;
    use super::*;
    use crate::metrics::fixture;

    #[test]
    fn champions_duos_and_rank_history() {
        let db = fixture::db();
        let per = db.read(|c| period(c, None)).unwrap();
        assert_eq!(
            per,
            Period {
                days: 30,
                longest: 30
            }
        );
        let ch = db.read(|c| champions(c, "a", per, None)).unwrap();
        assert_eq!(ch[0]["champion_name"], "Nidalee");
        assert_eq!(ch[0]["games"], 2);
        assert_eq!(ch[0]["winrate"], 1.0);
        assert_eq!(ch[0]["kda"], 5.0);
        // every fixture player is on team 100: a met b twice in 3 days, c never in the same game
        let d = db.read(|c| duos(c, "a", per)).unwrap();
        assert_eq!(d.as_array().unwrap().len(), 0, "needs 3 games together");
        db.write(|c| {
            c.execute_batch(
                "INSERT INTO stg_participants SELECT pw_match_key('EUW1_9'), player_id, 'EUW1_9', puuid, team_id, game_start, champion_id, champion_name, role, win, kills, deaths, assists, riot_id FROM stg_participants WHERE match_id = 'EUW1_1';
                 INSERT INTO stg_participants SELECT pw_match_key('EUW1_8'), player_id, 'EUW1_8', puuid, team_id, game_start, champion_id, champion_name, role, win, kills, deaths, assists, riot_id FROM stg_participants WHERE match_id = 'EUW1_1';
                 CREATE OR REPLACE TABLE player_games AS SELECT * FROM stg_participants;
                 CREATE TABLE prof_rank_history AS SELECT pw_player_id(puuid) AS player_id, * FROM (VALUES
                     ('a', make_timestamp(epoch_us(get_current_timestamp())) - INTERVAL '2 days', make_timestamp(epoch_us(get_current_timestamp())) - INTERVAL '1 day', 'RANKED_SOLO_5x5', 'MASTER', 'I', 900, 3700, 10, 5),
                     ('a', make_timestamp(epoch_us(get_current_timestamp())) - INTERVAL '20 days', make_timestamp(epoch_us(get_current_timestamp())) - INTERVAL '10 days', 'RANKED_SOLO_5x5', 'MASTER', 'I', 700, 3500, 8, 5),
                     ('a', make_timestamp(epoch_us(get_current_timestamp())) - INTERVAL '25 days', make_timestamp(epoch_us(get_current_timestamp())) - INTERVAL '6 days', 'RANKED_SOLO_5x5', 'DIAMOND', 'I', 75, 2775, 7, 5)
                 ) t(puuid, collected_at, seen_until, queue_type, tier, rank, league_points, ladder, wins, losses);",
            )?;
            Ok(())
        })
        .unwrap();
        let d = db.read(|c| duos(c, "a", per)).unwrap();
        assert_eq!(
            (d[0]["puuid"].clone(), d[0]["games"].clone()),
            (json!("b"), json!(4))
        );
        let week = Period {
            days: 7,
            longest: 30,
        };
        // a state still seen in the period is in it, even when it started before
        let w = db.read(|c| rank_history(c, "a", week)).unwrap();
        assert_eq!(
            w.as_array()
                .unwrap()
                .iter()
                .map(|r| r["ladder"].clone())
                .collect::<Vec<_>>(),
            [json!(2775), json!(3700)]
        );
        assert_eq!(
            db.read(|c| rank_history(c, "a", per)).unwrap()[0]["tier"],
            "DIAMOND"
        );
        assert_eq!(w[0]["queue_type"], "RANKED_SOLO_5x5");
        assert_eq!(
            db.read(|c| champions(c, "a", week, Some("TOP"))).unwrap(),
            json!([])
        );
    }
}
