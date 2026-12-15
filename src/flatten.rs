//! Riot JSON → flat typed tables (`riot_*`), flattened at collection time and written as Parquet lots.
//!
//! Columns are not listed by hand: every leaf field becomes a column named after its path joined by `_`
//! (`challenges_kda`, `damageStats_totalDamageDone`). Types are inferred per batch from the values seen;
//! a field Riot adds later is just one more column, and lots with different schemas are read together
//! with `union_by_name`.
use anyhow::{bail, Context, Result};
use arrow::array::{
    ArrayBuilder, ArrayRef, BooleanArray, BooleanBuilder, Float64Array, Float64Builder, Int32Array,
    Int64Array, Int64Builder, ListBuilder, StringArray, StringBuilder, TimestampMicrosecondArray,
};
use arrow::record_batch::RecordBatch;
use parquet::{
    arrow::ArrowWriter,
    basic::{Compression, ZstdLevel},
    file::properties::{WriterProperties, WriterVersion},
};
use serde_json::{Map, Value};
use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap},
    hash::{BuildHasherDefault, Hasher},
    path::{Path, PathBuf},
    sync::Arc,
};

/// Separates the segments of a field path while rows are accumulated (never appears in Riot field names).
const SEP: char = '\u{1f}';

pub struct Def {
    pub name: &'static str,
    /// Columns that come from the collection itself, not from the JSON object: written first.
    extras: &'static [(&'static str, Kind)],
    /// Top-level fields of the object that live in their own table.
    skip: &'static [&'static str],
    /// Dictionary encoding: good for values that repeat (events, damage), bad for ever-growing numbers
    /// (frames, participants), which delta encoding packs far better.
    dictionary: bool,
    /// Columns a view has even before the first lot, so that SQL reading the table works on an empty lab.
    pub seed: &'static str,
    /// Order of the rows of a compacted file (`pinkward compact`), empty to keep the order they were collected in.
    /// Rows clustered on the column every model filters on let the zone maps of each row group skip the others:
    /// a model of the elite monsters reads 1 % of the events instead of all of them.
    pub cluster: &'static str,
}

const DAMAGE_DIRECTIONS: [&str; 4] = [
    "victimDamageDealt",
    "victimDamageReceived",
    "victimTeamfightDamageDealt",
    "victimTeamfightDamageReceived",
];

const MATCH_KEY: &[(&str, Kind)] = &[("match_id", Kind::Str), ("collected_at", Kind::Ts)];
const FRAME_KEY: &[(&str, Kind)] = &[
    ("match_id", Kind::Str),
    ("collected_at", Kind::Ts),
    ("minute", Kind::Int32),
];
const EVENT_KEY: &[(&str, Kind)] = &[
    ("match_id", Kind::Str),
    ("collected_at", Kind::Ts),
    ("minute", Kind::Int32),
    ("event_index", Kind::Int32),
];
const DAMAGE_KEY: &[(&str, Kind)] = &[
    ("match_id", Kind::Str),
    ("collected_at", Kind::Ts),
    ("minute", Kind::Int32),
    ("event_index", Kind::Int32),
    ("direction", Kind::Str),
];
const ITEM_KEY: &[(&str, Kind)] = &[
    ("item_id", Kind::Str),
    ("collected_at", Kind::Ts),
    ("version", Kind::Str),
];
const PUUID_KEY: &[(&str, Kind)] = &[("puuid", Kind::Str), ("collected_at", Kind::Ts)];

const MATCHES: usize = 0;
const PARTICIPANTS: usize = 1;
const TEAMS: usize = 2;
const FRAMES: usize = 3;
const EVENTS: usize = 4;
const KILL_DAMAGE: usize = 5;
const LEAGUE: usize = 6;
const ACCOUNTS: usize = 7;
const ITEMS: usize = 8;

pub const DEFS: &[Def] = &[
    Def {
        name: "riot_matches",
        dictionary: false,
        extras: MATCH_KEY,
        skip: &["participants", "teams"],
        seed: "match_id VARCHAR, collected_at TIMESTAMP, gameStartTimestamp BIGINT, gameDuration BIGINT, gameVersion VARCHAR, queueId BIGINT",
        cluster: "",
    },
    Def {
        name: "riot_participants",
        dictionary: false,
        extras: MATCH_KEY,
        skip: &[],
        seed: "match_id VARCHAR, collected_at TIMESTAMP, participantId BIGINT, puuid VARCHAR, riotIdGameName VARCHAR, riotIdTagline VARCHAR, teamId BIGINT, teamPosition VARCHAR, championId BIGINT, championName VARCHAR, win BOOLEAN, kills BIGINT, deaths BIGINT, assists BIGINT, totalMinionsKilled BIGINT, neutralMinionsKilled BIGINT, goldEarned BIGINT, goldSpent BIGINT, totalDamageDealtToChampions BIGINT, totalDamageTaken BIGINT, damageDealtToTurrets BIGINT, damageDealtToBuildings BIGINT, totalTimeSpentDead BIGINT, totalAllyJungleMinionsKilled BIGINT, totalEnemyJungleMinionsKilled BIGINT, doubleKills BIGINT, tripleKills BIGINT, quadraKills BIGINT, pentaKills BIGINT, gameEndedInSurrender BOOLEAN, gameEndedInEarlySurrender BOOLEAN, teamEarlySurrendered BOOLEAN, visionScore BIGINT",
        cluster: "",
    },
    Def {
        name: "riot_teams",
        dictionary: false,
        extras: MATCH_KEY,
        skip: &[],
        seed: "match_id VARCHAR, collected_at TIMESTAMP, teamId BIGINT, win BOOLEAN",
        cluster: "",
    },
    Def {
        name: "riot_frames",
        dictionary: false,
        extras: FRAME_KEY,
        skip: &[],
        seed: "match_id VARCHAR, collected_at TIMESTAMP, minute INTEGER, participantId BIGINT, totalGold BIGINT, xp BIGINT, level BIGINT, minionsKilled BIGINT, jungleMinionsKilled BIGINT, damageStats_totalDamageDoneToChampions BIGINT",
        cluster: "",
    },
    Def {
        name: "riot_events",
        dictionary: true,
        extras: EVENT_KEY,
        skip: &DAMAGE_DIRECTIONS,
        seed: "match_id VARCHAR, collected_at TIMESTAMP, minute INTEGER, event_index INTEGER, \"type\" VARCHAR, \"timestamp\" BIGINT, participantId BIGINT, killerId BIGINT, victimId BIGINT, creatorId BIGINT, teamId BIGINT, killerTeamId BIGINT, assistingParticipantIds BIGINT[], position_x BIGINT, position_y BIGINT, bounty BIGINT, shutdownBounty BIGINT, buildingType VARCHAR, towerType VARCHAR, laneType VARCHAR, monsterType VARCHAR, monsterSubType VARCHAR, wardType VARCHAR, itemId BIGINT, skillSlot BIGINT, \"level\" BIGINT, levelUpType VARCHAR, killType VARCHAR, multiKillLength BIGINT, beforeId BIGINT, afterId BIGINT, goldGain BIGINT",
        cluster: "\"type\", match_id, \"timestamp\", event_index",
    },
    Def {
        name: "riot_kill_damage",
        dictionary: true,
        extras: DAMAGE_KEY,
        skip: &[],
        seed: "match_id VARCHAR, collected_at TIMESTAMP, minute INTEGER, event_index INTEGER, direction VARCHAR, basic BOOLEAN, magicDamage BIGINT, name VARCHAR, participantId BIGINT, physicalDamage BIGINT, spellName VARCHAR, spellSlot BIGINT, trueDamage BIGINT, \"type\" VARCHAR",
        cluster: "direction, match_id, minute, event_index",
    },
    Def {
        name: "riot_league",
        dictionary: true,
        extras: PUUID_KEY,
        skip: &[],
        seed: "puuid VARCHAR, collected_at TIMESTAMP, queueType VARCHAR, tier VARCHAR, \"rank\" VARCHAR, leaguePoints BIGINT, wins BIGINT, losses BIGINT",
        cluster: "",
    },
    Def {
        name: "riot_accounts",
        dictionary: true,
        extras: PUUID_KEY,
        skip: &[],
        seed: "puuid VARCHAR, collected_at TIMESTAMP, gameName VARCHAR, tagLine VARCHAR",
        cluster: "",
    },
    // Data Dragon `item.json` (static game data, one lot per game version): not a Riot API document of a match
    Def {
        name: "riot_items",
        dictionary: true,
        extras: ITEM_KEY,
        skip: &["description", "colloq", "image"],
        seed: "item_id VARCHAR, collected_at TIMESTAMP, version VARCHAR, name VARCHAR, gold_base BIGINT, gold_total BIGINT, gold_sell BIGINT, gold_purchasable BOOLEAN, \"into\" VARCHAR[], \"from\" VARCHAR[], tags VARCHAR[], depth BIGINT, consumed BOOLEAN, maps_11 BOOLEAN",
        cluster: "",
    },
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Null,
    Int,
    Float,
    Bool,
    Str,
    ListInt,
    ListFloat,
    ListBool,
    ListStr,
    ListEmpty,
    Int32,
    Ts,
}

/// Type of a column that holds values of both kinds. Anything irreconcilable becomes text.
fn join(a: Kind, b: Kind) -> Kind {
    use Kind::*;
    match (a, b) {
        (x, y) if x == y => x,
        (Null, x) | (x, Null) => x,
        (Int, Float) | (Float, Int) => Float,
        (ListEmpty, x @ (ListInt | ListFloat | ListBool | ListStr))
        | (x @ (ListInt | ListFloat | ListBool | ListStr), ListEmpty) => x,
        (ListInt, ListFloat) | (ListFloat, ListInt) => ListFloat,
        _ => Str,
    }
}

/// Cheap hash for short keys (field names, short strings): SipHash is the slowest part of a flat row otherwise.
#[derive(Default)]
struct Fx(u64);

impl Hasher for Fx {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;

/// Strings are interned per batch: the same match id, event type or spell name comes back on thousands of rows.
#[derive(Default)]
struct Pool {
    strings: Vec<String>,
    index: FxMap<String, u32>,
}

impl Pool {
    fn id(&mut self, s: &str) -> u32 {
        if let Some(&i) = self.index.get(s) {
            return i;
        }
        let i = self.strings.len() as u32;
        self.strings.push(s.to_string());
        self.index.insert(s.to_string(), i);
        i
    }
}

#[derive(Clone)]
enum Cell {
    Null,
    Int(i64),
    Float(f64),
    Bool(bool),
    /// Index in the batch's string pool.
    Str(u32),
    Int32(i32),
    Ts(i64),
    /// A list of scalars of one kind (`ListInt`…); elements may be null.
    List(Kind, Vec<Value>),
    /// A list of objects (or an empty object), kept as JSON text.
    Json(String),
}

impl Cell {
    fn kind(&self) -> Kind {
        match self {
            Cell::Null => Kind::Null,
            Cell::Int(_) => Kind::Int,
            Cell::Float(_) => Kind::Float,
            Cell::Bool(_) => Kind::Bool,
            Cell::Str(_) | Cell::Json(_) => Kind::Str,
            Cell::Int32(_) => Kind::Int32,
            Cell::Ts(_) => Kind::Ts,
            Cell::List(k, _) => *k,
        }
    }

    /// Text form, for columns that mix several types.
    fn text<'a>(&'a self, pool: &'a Pool) -> Option<Cow<'a, str>> {
        Some(match self {
            Cell::Null => return None,
            Cell::Int(i) => i.to_string().into(),
            Cell::Float(f) => f.to_string().into(),
            Cell::Bool(b) => b.to_string().into(),
            Cell::Str(i) => pool.strings[*i as usize].as_str().into(),
            Cell::Json(s) => s.as_str().into(),
            Cell::Int32(i) => i.to_string().into(),
            Cell::Ts(t) => t.to_string().into(),
            Cell::List(_, v) => serde_json::to_string(v).unwrap_or_default().into(),
        })
    }
}

fn cell_of(v: &Value, pool: &mut Pool) -> Cell {
    match v {
        Value::Null => Cell::Null,
        Value::Bool(b) => Cell::Bool(*b),
        Value::Number(n) => n
            .as_i64()
            .map(Cell::Int)
            .unwrap_or_else(|| Cell::Float(n.as_f64().unwrap_or(f64::NAN))),
        Value::String(s) => Cell::Str(pool.id(s)),
        Value::Array(a) => list_cell(a),
        Value::Object(_) => Cell::Json(v.to_string()),
    }
}

fn list_cell(a: &[Value]) -> Cell {
    let mut kind = Kind::ListEmpty;
    for e in a {
        let k = match e {
            Value::Null => continue,
            Value::Bool(_) => Kind::ListBool,
            Value::Number(n) if n.is_i64() => Kind::ListInt,
            Value::Number(_) => Kind::ListFloat,
            Value::String(_) => Kind::ListStr,
            _ => return Cell::Json(serde_json::to_string(a).unwrap_or_default()),
        };
        kind = join(kind, k);
        if kind == Kind::Str {
            return Cell::Json(serde_json::to_string(a).unwrap_or_default());
        }
    }
    Cell::List(kind, a.to_vec())
}

struct Column {
    kind: Kind,
    /// (row, value), nulls omitted.
    cells: Vec<(u32, Cell)>,
}

impl Column {
    fn new(kind: Kind) -> Self {
        Column {
            kind,
            cells: vec![],
        }
    }

    fn push(&mut self, row: u32, cell: Cell) {
        self.kind = join(self.kind, cell.kind());
        if !matches!(cell, Cell::Null) {
            self.cells.push((row, cell));
        }
    }

    fn array(&self, n: usize, pool: &Pool) -> ArrayRef {
        let mut dense: Vec<Option<&Cell>> = vec![None; n];
        for (r, c) in &self.cells {
            dense[*r as usize] = Some(c);
        }
        build(self.kind, &dense, pool)
    }

    /// Same, for a column stored as runs (`cells` hold the row where each value starts).
    fn array_of_runs(&self, n: usize, pool: &Pool) -> ArrayRef {
        let mut dense: Vec<Option<&Cell>> = vec![None; n];
        for (i, (start, c)) in self.cells.iter().enumerate() {
            let end = self.cells.get(i + 1).map_or(n, |(next, _)| *next as usize);
            dense[*start as usize..end].fill(Some(c));
        }
        build(self.kind, &dense, pool)
    }

    /// Key columns repeat the same value on many consecutive rows: only the changes are kept.
    fn push_run(&mut self, row: u32, cell: &Cell) {
        let same = match (self.cells.last().map(|(_, c)| c), cell) {
            (Some(Cell::Str(a)), Cell::Str(b)) => a == b,
            (Some(Cell::Int32(a)), Cell::Int32(b)) => a == b,
            (Some(Cell::Ts(a)), Cell::Ts(b)) => a == b,
            _ => false,
        };
        if !same {
            self.kind = join(self.kind, cell.kind());
            self.cells.push((row, cell.clone()));
        }
    }
}

fn build(kind: Kind, dense: &[Option<&Cell>], pool: &Pool) -> ArrayRef {
    {
        match kind {
            Kind::Int => Arc::new(Int64Array::from_iter(dense.iter().map(|c| match c {
                Some(Cell::Int(i)) => Some(*i),
                _ => None,
            }))),
            Kind::Float => Arc::new(Float64Array::from_iter(dense.iter().map(|c| match c {
                Some(Cell::Float(f)) => Some(*f),
                Some(Cell::Int(i)) => Some(*i as f64),
                _ => None,
            }))),
            Kind::Bool => Arc::new(BooleanArray::from_iter(dense.iter().map(|c| match c {
                Some(Cell::Bool(b)) => Some(*b),
                _ => None,
            }))),
            Kind::Int32 => Arc::new(Int32Array::from_iter(dense.iter().map(|c| match c {
                Some(Cell::Int32(i)) => Some(*i),
                _ => None,
            }))),
            Kind::Ts => Arc::new(TimestampMicrosecondArray::from_iter(dense.iter().map(
                |c| match c {
                    Some(Cell::Ts(t)) => Some(*t),
                    _ => None,
                },
            ))),
            Kind::ListInt => lists(dense, Int64Builder::new(), |b, e| {
                b.append_option(e.as_i64())
            }),
            Kind::ListFloat => lists(dense, Float64Builder::new(), |b, e| {
                b.append_option(e.as_f64())
            }),
            Kind::ListBool => lists(dense, BooleanBuilder::new(), |b, e| {
                b.append_option(e.as_bool())
            }),
            Kind::ListStr | Kind::ListEmpty => lists(dense, StringBuilder::new(), |b, e| {
                b.append_option(e.as_str())
            }),
            Kind::Str | Kind::Null => Arc::new(StringArray::from_iter(
                dense.iter().map(|c| c.and_then(|c| c.text(pool))),
            )),
        }
    }
}

fn lists<B: ArrayBuilder>(
    dense: &[Option<&Cell>],
    values: B,
    mut append: impl FnMut(&mut B, &Value),
) -> ArrayRef {
    let mut b = ListBuilder::new(values);
    for c in dense {
        match c {
            Some(Cell::List(_, v)) => {
                for e in v {
                    append(b.values(), e);
                }
                b.append(true);
            }
            _ => b.append(false),
        }
    }
    Arc::new(b.finish())
}

/// A field name at some depth. Rows of one table share most of their shape, so the walk follows this tree
/// instead of building and hashing a full path for every leaf.
#[derive(Default)]
struct Node {
    path: String,
    children: FxMap<String, usize>,
    /// Index in `Table::fields`, once a leaf value was seen here.
    col: Option<usize>,
}

struct Table {
    def: &'static Def,
    extras: Vec<Column>,
    /// `nodes[0]` is the root.
    nodes: Vec<Node>,
    /// (path, values) of every field seen, in order of appearance.
    fields: Vec<(String, Column)>,
    rows: u32,
}

impl Table {
    fn new(def: &'static Def) -> Self {
        Table {
            def,
            extras: def.extras.iter().map(|(_, k)| Column::new(*k)).collect(),
            nodes: vec![Node::default()],
            fields: vec![],
            rows: 0,
        }
    }

    fn add_row(&mut self, pool: &mut Pool, extras: &[Cell], obj: &Value) {
        let row = self.rows;
        for (col, cell) in self.extras.iter_mut().zip(extras) {
            col.push_run(row, cell);
        }
        if let Value::Object(m) = obj {
            self.walk(pool, m, 0, row, true);
        }
        self.rows += 1;
    }

    fn walk(&mut self, pool: &mut Pool, m: &Map<String, Value>, node: usize, row: u32, top: bool) {
        for (k, v) in m {
            if top && self.def.skip.contains(&k.as_str()) {
                continue;
            }
            let child = match self.nodes[node].children.get(k.as_str()) {
                Some(&c) => c,
                None => {
                    let parent = &self.nodes[node].path;
                    let path = if parent.is_empty() {
                        k.clone()
                    } else {
                        format!("{parent}{SEP}{k}")
                    };
                    self.nodes.push(Node {
                        path,
                        ..Node::default()
                    });
                    let c = self.nodes.len() - 1;
                    self.nodes[node].children.insert(k.clone(), c);
                    c
                }
            };
            match v {
                Value::Object(o) if !o.is_empty() => self.walk(pool, o, child, row, false),
                Value::Object(_) => self.put(child, row, Cell::Json("{}".into())),
                _ => {
                    let cell = cell_of(v, pool);
                    self.put(child, row, cell)
                }
            }
        }
    }

    fn put(&mut self, node: usize, row: u32, cell: Cell) {
        let i = match self.nodes[node].col {
            Some(i) => i,
            None => {
                self.fields
                    .push((self.nodes[node].path.clone(), Column::new(Kind::Null)));
                let i = self.fields.len() - 1;
                self.nodes[node].col = Some(i);
                i
            }
        };
        self.fields[i].1.push(row, cell);
    }

    /// Final column names: the extras, then the fields sorted by path. Names are case-insensitive in DuckDB,
    /// so a collision (`riotIdTagline` / `riotIdTagLine`) gets a `_2` suffix.
    fn names(&self) -> Vec<(usize, String)> {
        let mut taken: BTreeSet<String> = self
            .def
            .extras
            .iter()
            .map(|(n, _)| n.to_lowercase())
            .collect();
        let mut order: Vec<usize> = (0..self.fields.len()).collect();
        order.sort_by(|&a, &b| self.fields[a].0.cmp(&self.fields[b].0));
        order
            .into_iter()
            .map(|i| {
                let name = self.fields[i].0.replace(SEP, "_");
                let mut n = name.clone();
                let mut k = 2;
                while !taken.insert(n.to_lowercase()) {
                    n = format!("{name}_{k}");
                    k += 1;
                }
                (i, n)
            })
            .collect()
    }

    fn record_batch(&self, pool: &Pool) -> Result<Option<RecordBatch>> {
        if self.rows == 0 {
            return Ok(None);
        }
        let n = self.rows as usize;
        let mut cols: Vec<(String, ArrayRef)> = self
            .def
            .extras
            .iter()
            .zip(&self.extras)
            .map(|((name, _), c)| (name.to_string(), c.array_of_runs(n, pool)))
            .collect();
        for (i, name) in self.names() {
            cols.push((name, self.fields[i].1.array(n, pool)));
        }
        Ok(Some(RecordBatch::try_from_iter_with_nullable(
            cols.into_iter().map(|(n, a)| (n, a, true)),
        )?))
    }
}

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
                let version = Cell::Str(pool.id(v["version"].as_str().unwrap_or_default()));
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

#[cfg(test)]
mod tests {
    use super::*;
    use arrow::datatypes::{DataType, TimeUnit};
    use duckdb::Connection;
    use serde_json::json;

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
}
