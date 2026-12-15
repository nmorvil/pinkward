//! Shared test fixture: a small in-memory lab with three jungle players and games 1 to 21 days old.

use duckdb::Connection;

use super::{build, parse_metric, Metric};
use crate::db::Db;

pub fn memory_db() -> Db {
    let conn = Connection::open_in_memory().unwrap();
    crate::keys::install(&conn).unwrap();
    Db(std::sync::Arc::new(std::sync::Mutex::new(conn)))
}

/// Match, days ago, puuid, champion, value.
const GAMES: [(&str, i32, &str, &str, f64); 8] = [
    ("EUW1_1", 1, "a", "Nidalee", 10.0),
    ("EUW1_1", 1, "b", "Nidalee", 1.0),
    ("EUW1_2", 2, "a", "Nidalee", 20.0),
    ("EUW1_2", 2, "b", "Nidalee", 3.0),
    ("EUW1_3", 3, "a", "Lee Sin", 40.0),
    ("EUW1_4", 20, "b", "Lee Sin", 100.0),
    ("EUW1_4", 20, "c", "Nidalee", 5.0),
    ("EUW1_5", 21, "c", "Nidalee", 7.0),
];

/// `a`: 3 games in 3 days (2 on Nidalee, 1 on Lee Sin). `b`: 2 games in 3 days and an old one.
/// `c`: 2 games, both older than 14 days. Metric `m` (higher) and `l` (lower) hold the values below.
pub fn db() -> Db {
    let db = memory_db();
    let rows: Vec<String> = GAMES
        .iter()
        .map(|(m, d, p, c, _)| {
            format!("('{m}', '{p}', 100, make_timestamp(epoch_us(get_current_timestamp())) - INTERVAL '{d} days', {}, '{c}', 'JUNGLE', true, 2, 1, 3, '{}#1')", if *c == "Nidalee" { 1 } else { 2 }, p.to_uppercase())
        })
        .collect();
    db.with(|c| {
        c.execute_batch(&format!(
            "CREATE TABLE stg_participants AS SELECT pw_match_key(match_id) AS match_key, pw_player_id(puuid) AS player_id, * FROM (VALUES {}) t(match_id, puuid, team_id, game_start, champion_id, champion_name, role, win, kills, deaths, assists, riot_id);
             CREATE TABLE players AS SELECT pw_player_id(puuid) AS player_id, * FROM (VALUES
                 ('a', 'A#1', 'JUNGLE', 3, 1.0, 'MASTER', 'I', 500, true),
                 ('b', 'B#1', 'JUNGLE', 3, 1.0, 'CHALLENGER', 'I', 800, false),
                 ('c', 'C#1', 'JUNGLE', 2, 1.0, 'MASTER', 'I', 100, false)
             ) t(puuid, riot_id, main_role, games, winrate, tier, rank, league_points, tracked);
             SET VARIABLE percentile_min_games = 1;
             SET VARIABLE periods_days = '7,30';",
            rows.join(", ")
        ))?;
        Ok(())
    })
    .unwrap();
    build(&db, &metrics()).unwrap();
    db
}

/// The metrics of the fixture: `m` and `l` per game, `p` per player.
pub fn metrics() -> Vec<Metric> {
    let values: Vec<String> = GAMES
        .iter()
        .map(|(m, _, p, _, v)| format!("('{p}', '{m}', 'JUNGLE', {v})"))
        .collect();
    let per_match = |name: &str, header: &str| {
        parse_metric(
            name,
            &format!(
                "{header}\nSELECT pw_player_id(puuid) AS player_id, pw_match_key(match_id) AS match_key, role, value FROM (VALUES {}) t(puuid, match_id, role, value)",
                values.join(", ")
            ),
        )
        .unwrap()
    };
    vec![
        per_match("m", "-- category: combat\n-- featured: true"),
        per_match("l", "-- direction: lower"),
        parse_metric(
            "p",
            "-- grain: player\n-- direction: none\nSELECT pw_player_id(puuid) AS player_id, role, value, games FROM (VALUES ('a','JUNGLE',0.2,5),('b','JUNGLE',0.6,3)) t(puuid, role, value, games)",
        )
        .unwrap(),
    ]
}
