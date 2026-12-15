//! The pass plan: what each model is (view, table, incremental) and what it depends on.

use super::{
    flat::hash_of,
    model::{direct_deps, references, strip_sql, Materialized, Model},
};
use crate::{config::Config, flatten::DEFS, keys, metrics};
use anyhow::{bail, Result};
use std::collections::{BTreeMap, BTreeSet};

/// What a pass did to one model.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Outcome {
    View,
    Skipped,
    /// Rebuilt from every lot.
    Full,
    /// Rebuilt, and the result is identical to the previous one: nothing downstream has to move.
    Unchanged,
    /// Only the rows of the new lots were computed (number of lots).
    Appended(usize),
}

/// What the models are made of, worked out once per pass.
pub(super) struct Plan<'a> {
    pub(super) models: &'a [Model],
    /// Comment-free SQL.
    pub(super) sql: Vec<String>,
    pub(super) view: Vec<bool>,
    /// `unique_key` of the incremental models (fitted models are always complete).
    pub(super) key: Vec<Option<String>>,
    /// Keyed by a key that spans lots (`player_id`): the keys of the new lots are computed again from all their rows.
    pub(super) partition: Vec<bool>,
    /// Everything whose content feeds the model: the models it names, and, through the views among them, what they name.
    pub(super) feeds: Vec<BTreeSet<usize>>,
    /// Flat tables read by the model or by the views it reads.
    pub(super) riot_sources: Vec<BTreeSet<usize>>,
    /// Flat tables anywhere upstream (through tables too).
    pub(super) riot_closure: Vec<BTreeSet<usize>>,
    /// Some incremental model reads it (through views or not).
    pub(super) watched: Vec<bool>,
}

impl<'a> Plan<'a> {
    pub(super) fn new(models: &'a [Model], order: &[usize]) -> Result<Self> {
        let n = models.len();
        let deps = direct_deps(models);
        let ids: Vec<BTreeSet<String>> = models.iter().map(|m| references(&m.sql)).collect();
        let mut view = vec![false; n];
        let mut key = vec![None; n];
        for (i, m) in models.iter().enumerate() {
            let is_view = m.materialized()? == Materialized::View;
            let fit = crate::fit::spec(&m.sql)?.is_some();
            if is_view && (fit || m.unique_key().is_some()) {
                bail!(
                    "{}: a view cannot be incremental or fitted (`-- materialized: view`)",
                    m.path.display()
                );
            }
            view[i] = is_view;
            if !fit {
                key[i] = m.unique_key();
            }
            if let Some(k) = &key[i] {
                if !k.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    bail!("{}: invalid unique_key {k:?}", m.path.display());
                }
            }
        }
        let own_riot: Vec<BTreeSet<usize>> = ids
            .iter()
            .map(|ids| {
                (0..DEFS.len())
                    .filter(|&t| ids.contains(&DEFS[t].name.to_lowercase()))
                    .collect()
            })
            .collect();
        let mut feeds = vec![BTreeSet::new(); n];
        let mut riot_sources = vec![BTreeSet::new(); n];
        let mut riot_closure = vec![BTreeSet::new(); n];
        for &i in order {
            let mut f = BTreeSet::new();
            let mut src = own_riot[i].clone();
            let mut clo = own_riot[i].clone();
            for &d in &deps[i] {
                f.insert(d);
                clo.extend(riot_closure[d].iter().copied());
                if view[d] {
                    f.extend(feeds[d].iter().copied());
                    src.extend(riot_sources[d].iter().copied());
                }
            }
            feeds[i] = f;
            riot_sources[i] = src;
            riot_closure[i] = clo;
        }
        let mut watched = vec![false; n];
        for j in 0..n {
            if key[j].is_some() {
                for &d in &feeds[j] {
                    watched[d] = true;
                }
            }
        }
        let partition = key
            .iter()
            .map(|k| k.as_deref().is_some_and(|k| !keys::per_lot(k)))
            .collect();
        let sql = models
            .iter()
            .map(|m| {
                strip_sql(&m.sql, false)
                    .trim()
                    .trim_end_matches(';')
                    .to_string()
            })
            .collect();
        Ok(Plan {
            models,
            sql,
            view,
            key,
            partition,
            feeds,
            riot_sources,
            riot_closure,
            watched,
        })
    }

    /// Changes when the SQL, a param, or the SQL of a view it reads changes: the model must then be rebuilt from every lot.
    pub(super) fn fingerprint(&self, i: usize, cfg: &Config) -> String {
        let mut views: Vec<(&str, &str)> = self.feeds[i]
            .iter()
            .filter(|&&d| self.view[d])
            .map(|&d| (self.models[d].name.as_str(), self.sql[d].as_str()))
            .collect();
        views.sort();
        let fp = format!(
            "{:016x}",
            hash_of((&self.sql[i], format!("{:?}", cfg.params), views))
        );
        if self.arrival(i, cfg.storage.arrival) {
            format!("{fp}-arrival")
        } else {
            fp
        }
    }

    /// What each metric reads: the incremental tables (with their key), the other tables, the SQL of the views.
    pub(super) fn metric_deps(&self, metrics: &[metrics::Metric]) -> Vec<metrics::Deps> {
        let names: BTreeMap<String, usize> = self
            .models
            .iter()
            .enumerate()
            .map(|(i, m)| (m.name.to_lowercase(), i))
            .collect();
        metrics
            .iter()
            .map(|m| {
                let ids = references(&m.sql);
                let mut set: BTreeSet<usize> = BTreeSet::new();
                let mut raw = DEFS.iter().any(|d| ids.contains(&d.name.to_lowercase()));
                for (n, &j) in &names {
                    if ids.contains(n) {
                        set.insert(j);
                        if self.view[j] {
                            set.extend(self.feeds[j].iter().copied());
                            raw |= !self.riot_sources[j].is_empty();
                        }
                    }
                }
                let mut d = metrics::Deps {
                    raw,
                    ..Default::default()
                };
                for j in set {
                    let name = self.models[j].name.clone();
                    if self.view[j] {
                        d.views.push(format!("{name}: {}", self.sql[j]));
                    } else if let Some(k) = &self.key[j] {
                        d.incremental.push((name, k.clone()));
                    } else {
                        d.complete.push(name);
                    }
                }
                d
            })
            .collect()
    }

    /// The flat tables the metrics read, directly or through views.
    pub(super) fn metric_riot(&self, metrics: &[metrics::Metric]) -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        for m in metrics {
            let ids = references(&m.sql);
            out.extend((0..DEFS.len()).filter(|&t| ids.contains(&DEFS[t].name.to_lowercase())));
            for (j, model) in self.models.iter().enumerate() {
                if self.view[j] && ids.contains(&model.name.to_lowercase()) {
                    out.extend(self.riot_sources[j].iter().copied());
                }
            }
        }
        out
    }

    /// Incremental models whose tables the incremental model `i` reads: the ones keyed like it is (by lot, or by a
    /// key that spans lots).
    pub(super) fn incremental_upstream(&self, i: usize) -> Vec<usize> {
        self.feeds[i]
            .iter()
            .copied()
            .filter(|&d| self.key[d].is_some() && self.partition[d] == self.partition[i])
            .collect()
    }

    /// The table carries `_arrival`: an incremental model keyed by lot, with `[storage] arrival`.
    pub(super) fn arrival(&self, i: usize, on: bool) -> bool {
        on && self.key[i].is_some() && !self.partition[i]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(name: &str, sql: &str) -> Model {
        Model {
            name: name.into(),
            path: std::path::PathBuf::from(format!("{name}.sql")),
            sql: sql.into(),
        }
    }

    #[test]
    fn view_headers_are_checked() {
        let m = |sql: &str| model("x", sql).materialized();
        assert_eq!(m("SELECT 1").unwrap(), Materialized::Table);
        assert_eq!(
            m("-- materialized: view\nSELECT 1").unwrap(),
            Materialized::View
        );
        assert!(m("-- materialized: nope\nSELECT 1").is_err());
        let models = vec![model(
            "v",
            "-- materialized: view\n-- unique_key: match_id\nSELECT 1",
        )];
        assert!(Plan::new(&models, &[0]).is_err());
    }
}
