//! `pinkward import-json <dir>`: flattens old JSON lots (`kind=*/date=*/*.parquet`, columns `key, collected_at, body`)
//! into `data/riot`, one flat lot per old lot (same name, same day).
use crate::{collect::init_state, config::Config, db::Db, flatten::Batch};
use anyhow::{bail, Context, Result};
use duckdb::{params, Connection};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

fn quote(p: &Path) -> String {
    format!("'{}'", p.to_string_lossy().replace('\'', "''"))
}

type Lots = BTreeMap<(String, String), Vec<(String, PathBuf)>>;

/// `(date, file name)` → `(kind, path)` of every old lot.
fn find_lots(dir: &Path) -> Result<Lots> {
    let mut out = Lots::new();
    for kind_dir in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let kind_dir = kind_dir?.path();
        let Some(kind) = kind_dir
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("kind="))
        else {
            continue;
        };
        for date_dir in std::fs::read_dir(&kind_dir)? {
            let date_dir = date_dir?.path();
            let Some(date) = date_dir
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_prefix("date="))
            else {
                continue;
            };
            for f in std::fs::read_dir(&date_dir)? {
                let f = f?.path();
                if f.extension().is_some_and(|x| x == "parquet") {
                    let name = f.file_name().unwrap().to_string_lossy().into_owned();
                    out.entry((date.to_string(), name))
                        .or_default()
                        .push((kind.to_string(), f));
                }
            }
        }
    }
    Ok(out)
}

pub fn run(cfg: &Config, db: &Db, dir: &Path) -> Result<()> {
    let lots = find_lots(dir)?;
    if lots.is_empty() {
        bail!("no kind=*/date=*/*.parquet lot in {}", dir.display());
    }
    let conn = Connection::open_in_memory()?;
    let all = lots
        .values()
        .flatten()
        .map(|(_, f)| quote(f))
        .collect::<Vec<_>>()
        .join(", ");

    // A match collected twice keeps its latest copy; rank entries are a history, all kept.
    let mut latest: HashMap<(String, String), i64> = HashMap::new();
    {
        let mut st = conn.prepare(&format!(
            "SELECT kind, key, max(epoch_us(collected_at)) FROM read_parquet([{all}], hive_partitioning = true)
             WHERE kind <> 'league' GROUP BY ALL"
        ))?;
        for r in st.query_map([], |r| {
            Ok((
                (r.get::<_, String>(0)?, r.get::<_, String>(1)?),
                r.get::<_, i64>(2)?,
            ))
        })? {
            let (k, v) = r?;
            latest.insert(k, v);
        }
    }

    let (mut parse, mut flatten, mut write) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let mut games = 0usize;
    let mut known: Vec<(String, String)> = vec![];
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for ((date, name), files) in &lots {
        let mut batch = Batch::default();
        let mut matches = vec![];
        for (kind, file) in files {
            let mut st = conn.prepare(&format!(
                "SELECT key, epoch_us(collected_at), body FROM read_parquet({})",
                quote(file)
            ))?;
            let mut rows = st.query([])?;
            while let Some(r) = rows.next()? {
                let (key, at, body): (String, i64, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
                if kind != "league"
                    && (latest[&(kind.clone(), key.clone())] != at
                        || !seen.insert((kind.clone(), key.clone())))
                {
                    continue;
                }
                let t = Instant::now();
                let v: serde_json::Value =
                    serde_json::from_str(&body).with_context(|| format!("{kind} {key}"))?;
                parse += t.elapsed();
                let t = Instant::now();
                batch.add_value(kind, &key, at, &v)?;
                flatten += t.elapsed();
                if kind == "match" {
                    games += 1;
                    matches.push(key.clone());
                }
            }
        }
        let t = Instant::now();
        batch.write(&cfg.riot_dir(), date, name)?;
        write += t.elapsed();
        known.extend(matches.into_iter().map(|m| (m, name.clone())));
        println!("  {date}/{name}: {} matches so far", games);
    }
    init_state(db)?;
    db.with(|c| {
        c.execute_batch("BEGIN")?;
        let mut st = c.prepare("INSERT OR IGNORE INTO _state_matches VALUES (?, now(), ?)")?;
        for (m, lot) in &known {
            st.execute(params![m, lot])?;
        }
        c.execute_batch("COMMIT")?;
        Ok(())
    })?;
    let per = |d: Duration| d.as_secs_f64() * 1000.0 / games.max(1) as f64;
    println!(
        "{games} matches: parse {:.2} ms/game, flatten {:.2} ms/game, write {:.2} ms/game",
        per(parse),
        per(flatten),
        per(write)
    );
    Ok(())
}
