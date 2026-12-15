//! One flat table: its field tree, accumulated columns and conversion to a record batch.
use super::cells::{cell_of, Cell, Column, FxMap, Pool};
use super::defs::{Def, Kind};
use anyhow::Result;
use arrow::array::ArrayRef;
use arrow::record_batch::RecordBatch;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// Separates the segments of a field path while rows are accumulated (never appears in Riot field names).
const SEP: char = '\u{1f}';

/// A field name at some depth. Rows of one table share most of their shape, so the walk follows this tree
/// instead of building and hashing a full path for every leaf.
#[derive(Default)]
struct Node {
    path: String,
    children: FxMap<String, usize>,
    /// Index in `Table::fields`, once a leaf value was seen here.
    col: Option<usize>,
}

pub(super) struct Table {
    pub(super) def: &'static Def,
    extras: Vec<Column>,
    /// `nodes[0]` is the root.
    nodes: Vec<Node>,
    /// (path, values) of every field seen, in order of appearance.
    fields: Vec<(String, Column)>,
    pub(super) rows: u32,
}

impl Table {
    pub(super) fn new(def: &'static Def) -> Self {
        Table {
            def,
            extras: def.extras.iter().map(|(_, k)| Column::new(*k)).collect(),
            nodes: vec![Node::default()],
            fields: vec![],
            rows: 0,
        }
    }

    pub(super) fn add_row(&mut self, pool: &mut Pool, extras: &[Cell], obj: &Value) {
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

    pub(super) fn record_batch(&self, pool: &Pool) -> Result<Option<RecordBatch>> {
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
