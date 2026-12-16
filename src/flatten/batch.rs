//! A collection lot: Riot documents flattened into tables, read back for tests and written as Parquet files.
use super::cells::{Cell, Pool};
use super::defs::{
    ACCOUNTS, DAMAGE_DIRECTIONS, DEFS, EVENTS, FRAMES, ITEMS, KILL_DAMAGE, LEAGUE, MATCHES,
    PARTICIPANTS, TEAMS,
};
use super::table::Table;
use anyhow::{bail, Context, Result};
#[cfg(test)]
use arrow::record_batch::RecordBatch;
use parquet::{
    arrow::ArrowWriter,
    basic::{Compression, ZstdLevel},
    file::properties::{WriterProperties, WriterVersion},
};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

/// Everything flattened from the documents of one collection lot.
pub struct Batch {
    tables: Vec<Table>,
    pool: Pool,
}

impl Default for Batch {
    fn default() -> Self {
        Batch {
            tables: DEFS.iter().map(Table::new).collect(),
            pool: Pool::default(),
        }
    }
}

impl Batch {
    pub fn is_empty(&self) -> bool {
        self.tables.iter().all(|t| t.rows == 0)
    }

    /// Parses `body` and flattens it. `kind` is `account`, `league`, `match`, `timeline` or `items`;
    /// `key` is the puuid, or the match id. `at` is the collection time in microseconds since the epoch.
    pub fn add(&mut self, kind: &str, key: &str, at: i64, body: &str) -> Result<()> {
        let v: Value =
            serde_json::from_str(body).with_context(|| format!("parsing {kind} {key}"))?;
        self.add_value(kind, key, at, &v)
    }

    pub fn add_value(&mut self, kind: &str, key: &str, at: i64, v: &Value) -> Result<()> {
        let Batch { tables, pool } = self;
        let key_cell = Cell::Str(pool.id(key));
        let ts = Cell::Ts(at);
        match kind {
            "match" => {
                let info = &v["info"];
                let extras = [key_cell, ts];
                tables[MATCHES].add_row(pool, &extras, info);
                for (t, field) in [(PARTICIPANTS, "participants"), (TEAMS, "teams")] {
                    for o in info[field].as_array().into_iter().flatten() {
                        tables[t].add_row(pool, &extras, o);
                    }
                }
            }
            "timeline" => {
                let dirs = DAMAGE_DIRECTIONS.map(|d| Cell::Str(pool.id(d)));
                let frames = v["info"]["frames"]
                    .as_array()
                    .map_or(&[][..], |f| f.as_slice());
                // one participant after the other: consecutive rows are close in value, which compresses much better
                let players: BTreeSet<&String> = frames
                    .iter()
                    .filter_map(|f| f["participantFrames"].as_object())
                    .flat_map(|o| o.keys())
                    .collect();
                for p in players {
                    for (m, frame) in frames.iter().enumerate() {
                        if let Some(pf) = frame["participantFrames"].get(p.as_str()) {
                            tables[FRAMES].add_row(
                                pool,
                                &[key_cell.clone(), ts.clone(), Cell::Int32(m as i32)],
                                pf,
                            );
                        }
                    }
                }
                for (m, frame) in frames.iter().enumerate() {
                    let minute = Cell::Int32(m as i32);
                    for (i, ev) in frame["events"].as_array().into_iter().flatten().enumerate() {
                        let index = Cell::Int32(i as i32);
                        tables[EVENTS].add_row(
                            pool,
                            &[key_cell.clone(), ts.clone(), minute.clone(), index.clone()],
                            ev,
                        );
                        if ev["type"] == "CHAMPION_KILL" {
                            for (dir, cell) in DAMAGE_DIRECTIONS.iter().zip(&dirs) {
                                let extras = [
                                    key_cell.clone(),
                                    ts.clone(),
                                    minute.clone(),
                                    index.clone(),
                                    cell.clone(),
                                ];
                                for d in ev[*dir].as_array().into_iter().flatten() {
                                    tables[KILL_DAMAGE].add_row(pool, &extras, d);
                                }
                            }
                        }
                    }
                }
            }
            "league" => {
                for e in v.as_array().into_iter().flatten() {
                    tables[LEAGUE].add_row(pool, &[key_cell.clone(), ts.clone()], e);
                }
            }
            "account" => tables[ACCOUNTS].add_row(pool, &[key_cell, ts], v),
            // `key` is unused: the version is in the document
            "items" => {
                let version = v["version"]
                    .as_str()
                    .context("items document: missing or non-string version")?;
                let version = Cell::Str(pool.id(version));
                for (id, item) in v["data"].as_object().into_iter().flatten() {
                    let id = Cell::Str(pool.id(id));
                    tables[ITEMS].add_row(pool, &[id, ts.clone(), version.clone()], item);
                }
            }
            other => bail!("unknown document kind {other:?}"),
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn table(&self, name: &str) -> Option<RecordBatch> {
        self.tables
            .iter()
            .find(|t| t.def.name == name)
            .and_then(|t| t.record_batch(&self.pool).unwrap())
    }

    /// Writes one file per non-empty table, `<dir>/<table>/date=<day>/<name>`. Each file is written aside
    /// (`.tmp`) and all are renamed once every file is complete, so readers never see half a lot.
    pub fn write(&self, dir: &Path, day: &str, name: &str) -> Result<Vec<PathBuf>> {
        let mut pending: Vec<(PathBuf, PathBuf)> = vec![];
        for t in &self.tables {
            let Some(batch) = t.record_batch(&self.pool)? else {
                continue;
            };
            let folder = dir.join(t.def.name).join(format!("date={day}"));
            std::fs::create_dir_all(&folder)?;
            let tmp = folder.join(format!("{name}.tmp"));
            let props = WriterProperties::builder()
                .set_writer_version(WriterVersion::PARQUET_2_0)
                .set_dictionary_enabled(t.def.dictionary)
                .set_compression(Compression::ZSTD(ZstdLevel::try_new(3)?))
                .build();
            let mut w =
                ArrowWriter::try_new(std::fs::File::create(&tmp)?, batch.schema(), Some(props))?;
            w.write(&batch)?;
            w.close()?;
            pending.push((tmp, folder.join(name)));
        }
        for (tmp, dest) in &pending {
            std::fs::rename(tmp, dest).context("moving lot into place")?;
        }
        Ok(pending.into_iter().map(|(_, d)| d).collect())
    }
}
