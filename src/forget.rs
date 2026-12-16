//! `pinkward forget <puuid|riot id>`: erases a player from the raw flat tables and the derived tables, and keeps
//! them from being collected again (Riot's erasure requests). The persistent list is `_forgotten`.

use crate::{
    collect::state_tables,
    config::Config,
    db::Db,
    transform::{list_lots, riot_views, table_exists},
};
use anyhow::{Context, Result};
use duckdb::Connection;
use serde_json::Value;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Instant,
};

const DAMAGE_DIRECTIONS: [&str; 4] = [
    "victimDamageDealt",
    "victimDamageReceived",
    "victimTeamfightDamageDealt",
    "victimTeamfightDamageReceived",
];

/// The players erased from the lab, by puuid and by lower-cased Riot ID.
#[derive(Default, Clone)]
pub struct Forgotten {
    pub puuids: HashSet<String>,
    pub riot_ids: HashSet<String>,
}

impl Forgotten {
    pub fn is_empty(&self) -> bool {
        self.puuids.is_empty() && self.riot_ids.is_empty()
    }

    pub fn puuid(&self, puuid: &str) -> bool {
        !puuid.is_empty() && self.puuids.contains(puuid)
    }

    pub fn riot_id(&self, riot_id: &str) -> bool {
        self.riot_ids.contains(&riot_id.trim().to_lowercase())
    }

    pub fn participant(&self, puuid: &str, name: Option<&str>, tag: Option<&str>) -> bool {
        if self.puuid(puuid) {
            return true;
        }
        match (name, tag) {
            (Some(n), Some(t)) => self.riot_id(&format!("{n}#{t}")),
            _ => false,
        }
    }
}

pub fn state_table(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS _forgotten(puuid VARCHAR, riot_id VARCHAR, forgotten_at TIMESTAMP)",
    )?;
    Ok(())
}

pub fn load(db: &Db) -> Result<Forgotten> {
    db.with(|conn| {
        state_table(conn)?;
        let mut stmt = conn.prepare("SELECT puuid, riot_id FROM _forgotten")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<String>>(1)?,
            ))
        })?;
        let mut out = Forgotten::default();
        for row in rows {
            let (puuid, riot_id) = row?;
            if let Some(p) = puuid {
                let p = p.trim().to_string();
                if !p.is_empty() {
                    out.puuids.insert(p);
                }
            }
            if let Some(r) = riot_id {
                let r = r.trim().to_lowercase();
                if !r.is_empty() {
                    out.riot_ids.insert(r);
                }
            }
        }
        Ok(out)
    })
}

/// Removes a forgotten player's rows from a match and its timeline before they are flattened.
pub fn scrub(match_doc: &mut Value, timeline: &mut Value, forgotten: &Forgotten) {
    if forgotten.is_empty() {
        return;
    }
    let Some(parts) = match_doc["info"]["participants"].as_array_mut() else {
        return;
    };
    let mut removed = HashSet::new();
    parts.retain(|p| {
        let puuid = p["puuid"].as_str().unwrap_or("");
        let hit = forgotten.participant(
            puuid,
            p["riotIdGameName"].as_str(),
            p["riotIdTagline"].as_str(),
        );
        if hit {
            if let Some(id) = p["participantId"].as_i64() {
                removed.insert(id);
            }
        }
        !hit
    });
    if removed.is_empty() {
        return;
    }
    scrub_timeline(timeline, &removed);
}

fn scrub_timeline(timeline: &mut Value, removed: &HashSet<i64>) {
    let Some(frames) = timeline["info"]["frames"].as_array_mut() else {
        return;
    };
    for frame in frames {
        if let Some(map) = frame["participantFrames"].as_object_mut() {
            map.retain(|key, val| {
                let id = val["participantId"]
                    .as_i64()
                    .or_else(|| key.parse::<i64>().ok());
                !id.is_some_and(|i| removed.contains(&i))
            });
        }
        let Some(events) = frame["events"].as_array_mut() else {
            continue;
        };
        events.retain_mut(|ev| {
            for key in ["participantId", "killerId", "victimId", "creatorId"] {
                if ev[key].as_i64().is_some_and(|i| removed.contains(&i)) {
                    return false;
                }
            }
            if let Some(arr) = ev["assistingParticipantIds"].as_array_mut() {
                arr.retain(|v| !v.as_i64().is_some_and(|i| removed.contains(&i)));
            }
            for key in DAMAGE_DIRECTIONS {
                if let Some(arr) = ev[key].as_array_mut() {
                    arr.retain(|d| {
                        !d["participantId"]
                            .as_i64()
                            .is_some_and(|i| removed.contains(&i))
                    });
                }
            }
            true
        });
    }
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn quote_ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn quote_path(p: &Path) -> String {
    quote(&p.display().to_string())
}

fn column_exists(conn: &Connection, table: &str, column: &str) -> bool {
    conn.prepare(&format!(
        "SELECT {column} FROM {} LIMIT 0",
        quote_ident(table)
    ))
    .is_ok()
}

struct Touched {
    files: usize,
    bytes: u64,
}

fn rewrite_table(
    conn: &Connection,
    riot: &Path,
    lots: &[String],
    table: &str,
    condition: &str,
) -> Result<Touched> {
    if !lots.iter().any(|l| l.starts_with(&format!("{table}/"))) {
        return Ok(Touched { files: 0, bytes: 0 });
    }
    let glob = riot.join(table).join("**").join("*.parquet");
    let files: Vec<String> = conn
        .prepare(&format!(
            "SELECT DISTINCT t.filename
             FROM read_parquet({}, union_by_name = true, hive_partitioning = false, filename = true) t
             WHERE {condition} ORDER BY 1",
            quote_path(&glob)
        ))?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<_, _>>()?;
    let mut touched = Touched { files: 0, bytes: 0 };
    for file in files {
        let path = PathBuf::from(&file);
        let before = std::fs::metadata(&path)
            .with_context(|| format!("reading {}", path.display()))?
            .len();
        let total: i64 = conn.query_row(
            &format!(
                "SELECT count(*) FROM read_parquet({}, hive_partitioning = false) t",
                quote_path(&path)
            ),
            [],
            |r| r.get(0),
        )?;
        let keep: i64 = conn.query_row(
            &format!(
                "SELECT count(*) FROM read_parquet({}, union_by_name = true, hive_partitioning = false) t
                 WHERE NOT ({condition})",
                quote_path(&path)
            ),
            [],
            |r| r.get(0),
        )?;
        if keep == total {
            continue;
        }
        if keep == 0 {
            std::fs::remove_file(&path)?;
        } else {
            let tmp = path.with_extension("parquet.tmp");
            conn.execute_batch(&format!(
                "COPY (SELECT * EXCLUDE (file_row_number)
                       FROM read_parquet({}, union_by_name = true, hive_partitioning = false, file_row_number = true) t
                       WHERE NOT ({condition})
                       ORDER BY file_row_number)
                 TO {} (FORMAT parquet, COMPRESSION zstd, ROW_GROUP_SIZE 122880)",
                quote_path(&path),
                quote_path(&tmp)
            ))
            .with_context(|| format!("rewriting {}", path.display()))?;
            std::fs::rename(&tmp, &path)?;
        }
        touched.files += 1;
        let after = std::fs::metadata(&path).map_or(0, |m| m.len());
        touched.bytes += before.saturating_sub(after);
    }
    Ok(touched)
}

fn purge_derived(conn: &Connection, puuids: &[String]) -> Result<usize> {
    if puuids.is_empty() {
        return Ok(0);
    }
    let tables: Vec<String> = conn
        .prepare(
            "SELECT table_name FROM information_schema.tables
             WHERE table_schema = 'main' AND table_type = 'BASE TABLE' ORDER BY table_name",
        )?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<_, _>>()?;
    let mut removed = 0usize;
    for table in tables {
        if table == "_forgotten"
            || table.starts_with("_state_")
            || table.starts_with("sqlite_")
            || table.starts_with("duckdb_")
        {
            continue;
        }
        let qt = quote_ident(&table);
        let has_player = column_exists(conn, &table, "player_id");
        let has_puuid = column_exists(conn, &table, "puuid");
        if !has_player && !has_puuid {
            continue;
        }
        for puuid in puuids {
            if has_player {
                removed += conn.execute(
                    &format!("DELETE FROM {qt} WHERE player_id = pw_player_id(?)"),
                    [puuid.as_str()],
                )?;
            }
            if has_puuid {
                removed += conn.execute(
                    &format!("DELETE FROM {qt} WHERE puuid = ?"),
                    [puuid.as_str()],
                )?;
            }
        }
    }
    Ok(removed)
}

pub fn run(cfg: &Config, db: &Db, target: &str) -> Result<()> {
    let started = Instant::now();
    let target = target.trim();
    if target.is_empty() {
        anyhow::bail!("forget expects a puuid or a Riot ID (name#tag)");
    }
    state_tables(db)?;
    let riot = cfg.riot_dir();
    let tmp = cfg.storage.dir.join("tmp");
    std::fs::create_dir_all(&tmp)?;
    let mut puuids: Vec<String> = Vec::new();
    let mut puuid: Option<String> = None;
    let mut report = (0usize, 0u64, 0usize);
    db.with(|conn| {
        state_table(conn)?;
        conn.execute_batch(&format!(
            "SET memory_limit = {}; SET temp_directory = {}; SET preserve_insertion_order = true;",
            quote(&cfg.storage.memory_limit),
            quote_path(&tmp)
        ))?;
        let lots = list_lots(&riot);
        riot_views(conn, &riot, &lots)?;

        let mut riot_ids: Vec<String> = Vec::new();
        puuid = if target.contains('#') {
            riot_ids.push(target.to_lowercase());
            None
        } else {
            Some(target.to_string())
        };
        if puuid.is_none() {
            let riot_id = &riot_ids[0];
            let found: Option<String> = conn
                .query_row(
                    "SELECT puuid FROM riot_participants
                     WHERE lower(coalesce(riotIdGameName, '') || '#' || coalesce(riotIdTagline, '')) = ?
                     LIMIT 1",
                    [riot_id.as_str()],
                    |r| r.get(0),
                )
                .ok()
                .or_else(|| {
                    conn.query_row(
                        "SELECT puuid FROM riot_accounts
                         WHERE lower(coalesce(gameName, '') || '#' || coalesce(tagLine, '')) = ?
                         LIMIT 1",
                        [riot_id.as_str()],
                        |r| r.get(0),
                    )
                    .ok()
                })
                .or_else(|| {
                    conn.query_row(
                        "SELECT puuid FROM _state_players WHERE lower(riot_id) = ? LIMIT 1",
                        [riot_id.as_str()],
                        |r| r.get(0),
                    )
                    .ok()
                })
                .or_else(|| {
                    if table_exists(conn, "players").unwrap_or(false) {
                        conn.query_row(
                            "SELECT puuid FROM players WHERE lower(riot_id) = ? LIMIT 1",
                            [riot_id.as_str()],
                            |r| r.get(0),
                        )
                        .ok()
                    } else {
                        None
                    }
                });
            puuid = found;
        }
        if let Some(p) = &puuid {
            if !puuids.contains(p) {
                puuids.push(p.clone());
            }
        }
        // Also record the Riot ID when forgetting a puuid, so both identifiers are kept.
        if riot_ids.is_empty() {
            if let Some(p) = &puuid {
                let name: Option<String> = conn
                    .query_row(
                        "SELECT coalesce(gameName, '') || '#' || coalesce(tagLine, '')
                         FROM riot_accounts WHERE puuid = ? LIMIT 1",
                        [p.as_str()],
                        |r| r.get(0),
                    )
                    .ok()
                    .filter(|s: &String| !s.trim().is_empty() && s.contains('#'))
                    .or_else(|| {
                        conn.query_row(
                            "SELECT coalesce(riotIdGameName, '') || '#' || coalesce(riotIdTagline, '')
                             FROM riot_participants WHERE puuid = ? LIMIT 1",
                            [p.as_str()],
                            |r| r.get(0),
                        )
                        .ok()
                        .filter(|s: &String| !s.trim().is_empty() && s.contains('#'))
                    });
                if let Some(n) = name {
                    riot_ids.push(n.to_lowercase());
                }
            }
        }

        conn.execute_batch("CREATE OR REPLACE TEMP TABLE _forget_target(puuid VARCHAR, riot_id VARCHAR)")?;
        {
            let mut st = conn.prepare("INSERT INTO _forget_target VALUES (?, ?)")?;
            if riot_ids.is_empty() {
                st.execute([puuid.as_deref(), None])?;
            } else {
                for r in &riot_ids {
                    st.execute([puuid.as_deref(), Some(r.as_str())])?;
                }
            }
        }
        conn.execute_batch(
            "DELETE FROM _forgotten
             WHERE (puuid IS NOT NULL AND puuid IN (SELECT puuid FROM _forget_target))
                OR (riot_id IS NOT NULL AND lower(riot_id) IN (SELECT riot_id FROM _forget_target));",
        )?;
        {
            let mut st = conn.prepare(
                "INSERT INTO _forgotten SELECT puuid, riot_id, now()::TIMESTAMP FROM _forget_target",
            )?;
            st.execute([])?;
        }

        conn.execute_batch(
            "CREATE OR REPLACE TEMP TABLE _forget_puuids AS
             SELECT puuid FROM _forget_target WHERE puuid IS NOT NULL
             UNION
             SELECT p.puuid FROM riot_participants p JOIN _forget_target t
               ON t.riot_id IS NOT NULL
              AND lower(coalesce(p.riotIdGameName, '') || '#' || coalesce(p.riotIdTagline, '')) = t.riot_id
             UNION
             SELECT a.puuid FROM riot_accounts a JOIN _forget_target t
               ON t.riot_id IS NOT NULL
              AND lower(coalesce(a.gameName, '') || '#' || coalesce(a.tagLine, '')) = t.riot_id
             UNION
             SELECT s.puuid FROM _state_players s JOIN _forget_target t
               ON s.puuid = t.puuid OR (t.riot_id IS NOT NULL AND lower(s.riot_id) = t.riot_id);
             CREATE OR REPLACE TEMP TABLE _forget_parts AS
             SELECT DISTINCT p.match_id, p.participantId AS participant_id, p.puuid
             FROM riot_participants p JOIN _forget_puuids f ON f.puuid = p.puuid;
             CREATE OR REPLACE TEMP TABLE _forget_events(match_id VARCHAR, minute INTEGER, event_index INTEGER);
             INSERT INTO _forget_events
             SELECT DISTINCT e.match_id, e.minute, e.event_index
             FROM riot_events e JOIN _forget_parts f ON f.match_id = e.match_id
             WHERE e.participantId = f.participant_id OR e.killerId = f.participant_id
                OR e.victimId = f.participant_id OR e.creatorId = f.participant_id
                OR (e.assistingParticipantIds IS NOT NULL
                    AND list_contains(e.assistingParticipantIds, f.participant_id));
             CREATE OR REPLACE TEMP TABLE _forget_kill_events(match_id VARCHAR, minute INTEGER, event_index INTEGER);
             INSERT INTO _forget_kill_events SELECT * FROM _forget_events;",
        )?;
        if column_exists(conn, "riot_kill_damage", "participantId") {
            conn.execute_batch(
                "INSERT INTO _forget_kill_events
                 SELECT DISTINCT k.match_id, k.minute, k.event_index
                 FROM riot_kill_damage k JOIN _forget_parts f ON f.match_id = k.match_id
                 WHERE k.participantId = f.participant_id;",
            )
            .context("forget: reading riot_kill_damage")?;
        }

        let mut files = 0usize;
        let mut bytes = 0u64;
        let entries = [
            (
                "riot_participants",
                "EXISTS (SELECT 1 FROM _forget_parts f WHERE f.match_id = t.match_id AND f.participant_id = t.participantId)",
            ),
            (
                "riot_frames",
                "EXISTS (SELECT 1 FROM _forget_parts f WHERE f.match_id = t.match_id AND f.participant_id = t.participantId)",
            ),
            (
                "riot_events",
                "EXISTS (SELECT 1 FROM _forget_events e WHERE e.match_id = t.match_id AND e.minute = t.minute AND e.event_index = t.event_index)",
            ),
            (
                "riot_kill_damage",
                "EXISTS (SELECT 1 FROM _forget_kill_events e WHERE e.match_id = t.match_id AND e.minute = t.minute AND e.event_index = t.event_index)",
            ),
            (
                "riot_league",
                "EXISTS (SELECT 1 FROM _forget_puuids p WHERE p.puuid = t.puuid)",
            ),
            (
                "riot_accounts",
                "EXISTS (SELECT 1 FROM _forget_puuids p WHERE p.puuid = t.puuid)",
            ),
        ];
        for (table, condition) in entries {
            let t = rewrite_table(conn, &riot, &lots, table, condition)?;
            files += t.files;
            bytes += t.bytes;
        }

        // Derived rows of the player go now; the models, metrics and ratings are rebuilt from the cleaned raw data.
        let removed = crate::db::transaction(conn, || {
            // State of the collection: the player's mappings go; the match ids stay known.
            for (table, sql) in [
                (
                    "_state_players",
                    "DELETE FROM _state_players WHERE puuid IN (SELECT puuid FROM _forget_puuids)
                     OR lower(riot_id) IN (SELECT riot_id FROM _forget_target WHERE riot_id IS NOT NULL)",
                ),
                (
                    "_state_match_ids",
                    "DELETE FROM _state_match_ids WHERE puuid IN (SELECT puuid FROM _forget_puuids)",
                ),
                (
                    "_state_league_players",
                    "DELETE FROM _state_league_players WHERE puuid IN (SELECT puuid FROM _forget_puuids)",
                ),
            ] {
                // A table the collection never needed (no league listed yet) has nothing to erase.
                if table_exists(conn, table)? {
                    conn.execute(sql, [])
                        .with_context(|| format!("forget: erasing {table}"))?;
                }
            }
            let removed = purge_derived(conn, &puuids)?;
            for table in [
                "_state_models",
                "_state_lots",
                "_state_fit",
                "_state_gen",
                "_state_metrics",
                "_state_moved_player_id",
                "_metric_done",
            ] {
                if table_exists(conn, table)? {
                    conn.execute_batch(&format!("DELETE FROM {table}"))
                        .with_context(|| format!("forget: clearing {table}"))?;
                }
            }
            Ok(removed)
        })?;
        report = (files, bytes, removed);
        Ok(())
    })?;

    let (files, bytes, removed) = report;
    let label = puuid
        .as_deref()
        .map_or_else(|| target.to_string(), |p| format!("{p} ({target})"));
    println!(
        "forgot {label}: {files} raw files rewritten or removed ({:.2} MB freed), {removed} derived rows deleted ({:.1?})",
        bytes as f64 / 1e6,
        started.elapsed()
    );
    if puuid.is_none() && !target.contains('#') {
        println!("no data found for that puuid; the id is blocked for future collection");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flatten::Batch;
    use serde_json::json;

    fn cfg(dir: &Path) -> Config {
        toml::from_str(&format!(
            "platform = \"euw1\"\nregion = \"europe\"\n
             [collect]\nqueue = 420\nhistory_days = 30\nmax_share = 0.5\nlot_size = 100\ninterval_minutes = 30\nleagues = [\"MASTER\"]\n
             [storage]\ndir = {:?}\nmemory_limit = \"1GB\"\n
             [serve]\naddr = \"127.0.0.1:0\"\n",
            dir.display().to_string()
        ))
        .unwrap()
    }

    #[test]
    fn scrub_removes_the_player_from_match_and_timeline() {
        let mut m = json!({"info": {"participants": [
            {"puuid": "keep", "participantId": 1, "riotIdGameName": "Keep", "riotIdTagline": "EUW"},
            {"puuid": "gone", "participantId": 2, "riotIdGameName": "Gone", "riotIdTagline": "EUW"}
        ]}});
        let mut t = json!({"info": {"frames": [{"participantFrames": {
            "1": {"participantId": 1, "totalGold": 500},
            "2": {"participantId": 2, "totalGold": 500}
        }, "events": [
            {"type": "WARD_PLACED", "participantId": 1, "wardType": "YELLOW"},
            {"type": "WARD_PLACED", "participantId": 2, "wardType": "YELLOW"},
            {"type": "CHAMPION_KILL", "killerId": 1, "victimId": 2, "assistingParticipantIds": [3],
             "victimDamageDealt": [{"participantId": 1}, {"participantId": 2}], "victimDamageReceived": [{"participantId": 2}]}
        ]}]}});
        let mut f = Forgotten::default();
        f.puuids.insert("gone".into());
        scrub(&mut m, &mut t, &f);
        let parts = m["info"]["participants"].as_array().unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0]["puuid"], "keep");
        let frames = &t["info"]["frames"][0];
        assert!(frames["participantFrames"].get("2").is_none());
        assert!(frames["participantFrames"].get("1").is_some());
        let ev = frames["events"].as_array().unwrap();
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0]["type"], "WARD_PLACED");
        assert_eq!(ev[0]["participantId"], 1);
    }

    #[test]
    fn forget_rewrites_raw_lots_and_blocks_the_player() {
        let dir = std::env::temp_dir().join(format!("pinkward-forget-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = cfg(&dir);
        let db = Db::open(&cfg).unwrap();
        state_tables(&db).unwrap();
        let mut b = Batch::default();
        let m = json!({"info": {"gameDuration": 1800, "participants": [
            {"puuid": "gone", "participantId": 1, "riotIdGameName": "Gone", "riotIdTagline": "EUW", "teamId": 100, "win": true, "kills": 2},
            {"puuid": "keep", "participantId": 2, "riotIdGameName": "Keep", "riotIdTagline": "EUW", "teamId": 100, "win": true, "kills": 1}
        ], "teams": [{"teamId": 100, "win": true}]}});
        let t = json!({"info": {"frames": [{"participantFrames": {
            "1": {"participantId": 1, "totalGold": 500},
            "2": {"participantId": 2, "totalGold": 500}
        }, "events": [
            {"type": "CHAMPION_KILL", "timestamp": 1000, "killerId": 1, "victimId": 2, "position": {"x": 1, "y": 2}},
            {"type": "WARD_PLACED", "timestamp": 2000, "wardType": "YELLOW", "creatorId": 2, "position": {"x": 1, "y": 2}}
        ]}]}});
        b.add_value("match", "EUW1_1", 1_796_000_000_000_000, &m)
            .unwrap();
        b.add_value("timeline", "EUW1_1", 1_796_000_000_000_000, &t)
            .unwrap();
        b.add_value(
            "account",
            "gone",
            1_796_000_000_000_000,
            &json!({"puuid": "gone", "gameName": "Gone", "tagLine": "EUW"}),
        )
        .unwrap();
        b.add_value(
            "account",
            "keep",
            1_796_000_000_000_000,
            &json!({"puuid": "keep", "gameName": "Keep", "tagLine": "EUW"}),
        )
        .unwrap();
        b.add_value(
            "league",
            "gone",
            1_796_000_000_000_000,
            &json!([{"puuid": "gone", "queueType": "RANKED_SOLO_5x5", "tier": "MASTER"}]),
        )
        .unwrap();
        b.write(
            &cfg.riot_dir(),
            "2026-12-14",
            "lot-20261214T100000000.parquet",
        )
        .unwrap();

        run(&cfg, &db, "Gone#EUW").unwrap();
        let f = load(&db).unwrap();
        assert!(f.puuid("gone"));
        assert!(f.riot_id("Gone#EUW"));
        db.with(|c| {
            riot_views(c, &cfg.riot_dir(), &list_lots(&cfg.riot_dir()))?;
            let p: i64 = c.query_row(
                "SELECT count(*) FROM riot_participants WHERE puuid = 'gone'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(p, 0);
            let keep: i64 = c.query_row(
                "SELECT count(*) FROM riot_participants WHERE puuid = 'keep'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(keep, 1);
            let fr: i64 = c.query_row(
                "SELECT count(*) FROM riot_frames WHERE participantId = 1",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(fr, 0);
            let fr2: i64 = c.query_row(
                "SELECT count(*) FROM riot_frames WHERE participantId = 2",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(fr2, 1);
            let ev: i64 = c.query_row(
                "SELECT count(*) FROM riot_events WHERE match_id = 'EUW1_1'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(ev, 1, "the kill involving the forgotten player is gone");
            let acc: i64 = c.query_row(
                "SELECT count(*) FROM riot_accounts WHERE puuid = 'gone'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(acc, 0);
            let lg: i64 = c.query_row(
                "SELECT count(*) FROM riot_league WHERE puuid = 'gone'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(lg, 0);
            let mg: i64 = c.query_row(
                "SELECT count(*) FROM riot_matches WHERE match_id = 'EUW1_1'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(mg, 1, "the match and the other players stay");
            Ok(())
        })
        .unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }
}
