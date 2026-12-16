//! Value cells, string interning and conversion of columns to Arrow arrays.
use super::defs::{join, Kind};
use arrow::array::{
    ArrayBuilder, ArrayRef, BooleanArray, BooleanBuilder, Float64Array, Float64Builder, Int32Array,
    Int64Array, Int64Builder, ListBuilder, StringArray, StringBuilder, TimestampMicrosecondArray,
};
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
    sync::Arc,
};

/// Cheap hash for short keys (field names, short strings): SipHash is the slowest part of a flat row otherwise.
#[derive(Default)]
pub(super) struct Fx(u64);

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

pub(super) type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;

/// Strings are interned per batch: the same match id, event type or spell name comes back on thousands of rows.
#[derive(Default)]
pub(super) struct Pool {
    strings: Vec<String>,
    index: FxMap<String, u32>,
}

impl Pool {
    pub(super) fn id(&mut self, s: &str) -> u32 {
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
pub(super) enum Cell {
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

pub(super) fn cell_of(v: &Value, pool: &mut Pool) -> Cell {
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

pub(super) struct Column {
    kind: Kind,
    /// (row, value), nulls omitted.
    cells: Vec<(u32, Cell)>,
}

impl Column {
    pub(super) fn new(kind: Kind) -> Self {
        Column {
            kind,
            cells: vec![],
        }
    }

    pub(super) fn push(&mut self, row: u32, cell: Cell) {
        self.kind = join(self.kind, cell.kind());
        if !matches!(cell, Cell::Null) {
            self.cells.push((row, cell));
        }
    }

    pub(super) fn array(&self, n: usize, pool: &Pool) -> ArrayRef {
        let mut dense: Vec<Option<&Cell>> = vec![None; n];
        for (r, c) in &self.cells {
            dense[*r as usize] = Some(c);
        }
        build(self.kind, &dense, pool)
    }

    /// Same, for a column stored as runs (`cells` hold the row where each value starts).
    pub(super) fn array_of_runs(&self, n: usize, pool: &Pool) -> ArrayRef {
        let mut dense: Vec<Option<&Cell>> = vec![None; n];
        for (i, (start, c)) in self.cells.iter().enumerate() {
            let end = self.cells.get(i + 1).map_or(n, |(next, _)| *next as usize);
            dense[*start as usize..end].fill(Some(c));
        }
        build(self.kind, &dense, pool)
    }

    /// Key columns repeat the same value on many consecutive rows: only the changes are kept.
    pub(super) fn push_run(&mut self, row: u32, cell: &Cell) {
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
