//! The metrics pass: incremental detection, full and new-game computation, insertion and state update.

use anyhow::{Context, Result};
use duckdb::{params, Connection};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

use super::aggregate::{aggregate, rank, ChampionMetrics};
use super::masks::{arrival_ranges, Masks};
use super::model::{Grain, Metric};
#[cfg(test)]
use super::reports::player_list;
use super::runs::{Runs, PLAYER_CHUNK_ROWS};
use super::sql::{count, periods, score_sql, wrap};
use super::state::{
    exists, has_column, metric_sig, model_versions, state_read, state_table, state_write,
    state_write_all,
};
use crate::{
    db::Db,
    hash::hex,
    sql::{ident, lit},
};

/// What a metric reads, worked out by the transform engine from its SQL (see `Stage`).
#[derive(Debug, Clone, Default)]
pub struct Deps {
    /// Incremental tables it reads (through views too) and their key column.
    pub incremental: Vec<(String, String)>,
    /// The other tables it reads: complete tables and fitted models.
    pub complete: Vec<String>,
    /// SQL of the views it reads: a change of a view is a change of the metric.
    pub views: Vec<String>,
    /// Reads a flat `riot_*` table directly: nothing can tell which games it depends on.
    pub raw: bool,
}

/// What the transform engine tells the metrics stage, so that it computes only what changed.
pub struct Stage<'a> {
    /// One entry per metric, in the order of the metrics.
    pub deps: &'a [Deps],
    /// One entry per metric: the `[params]` it reads, in its SQL and its views (`Config::params_read`). A change
    /// rebuilds that metric only.
    pub params: Vec<String>,
    /// Name of the main database, to read a table that a temporary view of the same name hides.
    pub db_name: String,
    /// Incremental tables carry `_arrival` (`[storage] arrival`).
    pub arrival: bool,
    /// The players are ranked again (references, percentiles, ratings, `player_list`) when the last ranking is at
    /// least this old (µs; 0: at every pass), or when something else than their averages changed.
    pub rank_interval_us: i64,
    /// The ratings as the ratings stage computes them (`ratings::signature`): a change ranks again.
    pub ratings_sig: String,
}

/// One unit of work of a pass, for the history (`_run_stats`).
#[derive(Debug, Clone)]
pub struct Run {
    pub model: String,
    pub outcome: &'static str,
    pub ms: f64,
    pub rows: Option<i64>,
}

/// What the stage did.
#[derive(Debug, Default)]
pub struct StageOut {
    pub runs: Vec<Run>,
    /// Anything the ratings read was rebuilt.
    pub changed: bool,
    /// The players were ranked again: the ratings and `player_list` are to be computed again in full. Else, when
    /// `changed`, only the rows of `player_list` of the players whose averages were computed again
    /// (`_agg_players`, left for the ratings stage).
    pub ranked: bool,
}

enum How {
    /// Up to date.
    Keep,
    /// Computed for the games that are new to the metrics only.
    New,
    /// A player-grain metric computed for the players whose rows moved in the tables it reads (`_state_moved_*`).
    Players,
    /// Computed again for every game.
    Full,
}

/// What a ranking writes: the metrics stage ranks again when one is missing.
const RANKED: [&str; 5] = [
    "metric_reference",
    "player_percentiles",
    "player_champion_percentiles",
    "player_rating",
    "player_list",
];

const OUTPUTS: [&str; 10] = [
    "metric_catalog",
    "player_games",
    "metric_values",
    "metric_profile",
    "metric_reference",
    "metric_player",
    "player_champion_metric",
    "player_percentiles",
    "player_period",
    "metric_periods",
];

/// Builds the metrics with nothing remembered: everything from scratch (the engine and API tests).
#[cfg(test)]
pub fn build(db: &Db, metrics: &[Metric]) -> Result<()> {
    build_stage(db, metrics, None, &BTreeSet::new())?;
    // Without the ratings stage, the list of players has no rating.
    db.write(|c| player_list(c, NO_SCORES, false))
}

/// The scores of `player_list` when there is no rating.
pub const NO_SCORES: &str =
    "SELECT NULL::BIGINT, NULL::VARCHAR, NULL::INTEGER, NULL::DOUBLE[] WHERE false";

/// `build`, with the metrics of these ratings averaged per champion.
#[cfg(test)]
pub fn build_rated(db: &Db, metrics: &[Metric], ratings: &[crate::ratings::Rating]) -> Result<()> {
    build_stage(db, metrics, None, &crate::ratings::weighted(ratings)).map(|_| ())
}

/// Builds metric_catalog, player_games, metric_values (match grain: every player of every collected
/// match), metric_profile (player grain), then for every period of
/// `periods_days`: metric_reference (the distribution each player is ranked in), metric_player
/// (average, regularity and percentile of every player of `players`), player_period (games, win
/// rate and main role in the period) and metric_periods.
/// A player's average (or profile value) is ranked among those of every player with at least
/// `percentile_min_games` games in that role and period.
///
/// With a `stage` (a pass of the engine) nothing is computed again when nothing it reads changed and the day is the
/// same, and a match-grain metric only runs on the games that are new to it, unless its SQL, the params or a table
/// it reads that is rebuilt (not just extended) changed. The averages, percentiles and references are always
/// recomputed from `metric_values`, which is cheap: the SELECT of a metric is not.
///
/// `rated`: the metrics the ratings weigh, averaged per champion with the featured ones.
pub fn build_stage(
    db: &Db,
    metrics: &[Metric],
    stage: Option<&Stage>,
    rated: &BTreeSet<String>,
) -> Result<StageOut> {
    db.write(|conn| {
        let started = Instant::now();
        let mut out = StageOut::default();
        let periods = periods(conn)?;
        let longest = *periods.last().expect("at least one period");
        if let Some(st) = stage {
            state_table(conn)?;
            debug_assert_eq!(st.deps.len(), metrics.len());
        }
        // A lab with no metric (or a test of the transform engine alone) has only a catalog to build.
        let state = if stage.is_some() { state_read(conn) } else { BTreeMap::new() };
        let versions = if stage.is_some() { model_versions(conn) } else { BTreeMap::new() };
        let default_deps = Deps { raw: true, ..Deps::default() };
        let deps = |i: usize| stage.map_or(&default_deps, |s| &s.deps[i]);
        let params = |i: usize| stage.map_or("", |s| s.params[i].as_str());

        let sigs: Vec<String> =
            (0..metrics.len()).map(|i| metric_sig(&metrics[i], deps(i), params(i), &versions)).collect();
        let outputs_exist = metrics.is_empty() || OUTPUTS.iter().all(|t| exists(conn, t));
        // Tables of an earlier version, keyed by Riot's strings, are rebuilt from scratch.
        let have_state = stage.is_some()
            && has_column(conn, "metric_values", "match_key")
            && has_column(conn, "_metric_done", "match_key");
        let today: String =
            conn.query_row("SELECT strftime(get_current_timestamp(), '%Y-%m-%d')", [], |r| r.get(0))?;
        let ver = |t: &str| versions.get(t).map_or(0, |v| v.1);
        let vars: Option<String> = conn.query_row(
            "SELECT CAST(getvariable('periods_days') AS VARCHAR) || '/' || CAST(getvariable('percentile_min_games') AS VARCHAR)",
            [],
            |r| r.get(0),
        )?;
        // What the catalog says about the metrics: the texts are not part of a metric's own signature.
        let catalog_sig = hex(
            metrics
                .iter()
                .map(|m| (&m.name, &m.label, &m.short, &m.description, &m.i18n, m.direction.as_str(), &m.unit, &m.category, m.grain.as_str(), m.featured))
                .collect::<Vec<_>>(),
        );
        // The match metrics averaged per champion: the featured ones (the player sheet) and those a rating weighs.
        let champion_list: Vec<String> = metrics
            .iter()
            .filter(|m| m.grain == Grain::Match && (m.featured || rated.contains(&m.name)))
            .map(|m| m.name.clone())
            .collect();
        let pcm_sig = hex(&champion_list);
        let stage_sig = hex((&sigs, &catalog_sig, ver("stg_participants"), ver("players"), &vars, &today, &pcm_sig));
        // The games new to the stage, read once: `_metric_done` is extended by each pass, not rebuilt from every game.
        let new_matches: i64 = if have_state && !metrics.is_empty() {
            conn.execute_batch(
                "CREATE OR REPLACE TEMP TABLE _metric_new AS
                 SELECT DISTINCT match_key FROM stg_participants WHERE match_key IS NOT NULL AND match_key NOT IN (SELECT match_key FROM _metric_done)",
            )?;
            count(conn, "_metric_new")?
        } else {
            0
        };
        let known = |i: usize| state.get(&format!("metric:{}", metrics[i].name)) == Some(&sigs[i]);
        // The tables keyed by player whose players moved since the stage last read them.
        let moved_tables: BTreeSet<String> = if have_state && exists(conn, "_state_moved_player_id") {
            let mut stmt = conn.prepare("SELECT DISTINCT model FROM _state_moved_player_id")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<_, _>>()?
        } else {
            BTreeSet::new()
        };
        let how: Vec<How> = (0..metrics.len())
            .map(|i| {
                let m = &metrics[i];
                let d = deps(i);
                if !have_state || !outputs_exist || !known(i) {
                    How::Full
                } else if m.grain == Grain::Player {
                    // Every table it reads is either unchanged or keyed by player (`metric_sig`).
                    if d.raw && new_matches > 0 {
                        How::Full
                    } else if d.incremental.iter().any(|(t, _)| moved_tables.contains(t)) {
                        How::Players
                    } else {
                        How::Keep
                    }
                } else if new_matches == 0 {
                    How::Keep
                } else if d.raw
                    || d.incremental.is_empty()
                    || d.incremental.iter().any(|(_, k)| k != "match_key")
                {
                    How::Full
                } else {
                    How::New
                }
            })
            .collect();
        // `PINKWARD_NOW` (epoch µs) sets the moment by hand: two passes then compare, whatever time they run at.
        let now_us: i64 = match std::env::var("PINKWARD_NOW") {
            Ok(v) => v.trim().parse().context("PINKWARD_NOW: epoch microseconds")?,
            Err(_) => conn.query_row("SELECT epoch_us(get_current_timestamp())", [], |r| r.get(0))?,
        };
        // The players are ranked at most every `rank_interval_us`, unless what they are ranked by changed: their averages
        // move with every lot, but a ranking reads every player. The averages computed since the last ranking wait
        // for the next one (`pending`), which a pass with nothing new also makes once it is due.
        let ranked_at: Option<i64> = state.get("rank_now").and_then(|v| v.parse().ok());
        let pending = !metrics.is_empty()
            && (ranked_at.is_none() || state.get("agg_now") != state.get("rank_now"));
        let rank_due = match stage {
            None => true,
            Some(st) => {
                st.rank_interval_us <= 0
                    || ranked_at.is_none_or(|at| now_us - at >= st.rank_interval_us)
                    || state.get("ratings") != Some(&st.ratings_sig)
                    || !RANKED.iter().all(|t| exists(conn, t))
            }
        };
        if stage.is_some()
            && outputs_exist
            && new_matches == 0
            && how.iter().all(|h| matches!(h, How::Keep))
            && state.get("stage") == Some(&stage_sig)
            && !(pending && rank_due)
        {
            conn.execute_batch("DROP TABLE IF EXISTS _metric_new")?;
            tracing::info!("metrics: up to date");
            out.runs.push(Run { model: "metrics".into(), outcome: "skipped", ms: started.elapsed().as_secs_f64() * 1000.0, rows: None });
            return Ok(out);
        }
        out.changed = true;
        crate::transform::mark("metrics: state");

        // The whole stage is one transaction: one commit, and the API sees every table change at once.
        let res = crate::db::transaction(conn, || -> Result<(Vec<Run>, bool)> {
            let t = Instant::now();
            // Written again only when a header changed: an unchanged table is not one more to checkpoint.
            let rows_sig = &catalog_sig;
            if state.get("catalog_rows") != Some(rows_sig)
                || !exists(conn, "metric_catalog")
                || !exists(conn, "metric_i18n")
            {
                conn.execute_batch(
                    "CREATE OR REPLACE TABLE metric_catalog(metric VARCHAR, label VARCHAR, short VARCHAR, description VARCHAR, direction VARCHAR, unit VARCHAR, category VARCHAR, grain VARCHAR, featured BOOLEAN)",
                )?;
                let mut app = conn.appender("metric_catalog")?;
                for m in metrics {
                    app.append_row(params![m.name, m.label, m.short, m.description, m.direction.as_str(), m.unit, m.category, m.grain.as_str(), m.featured])?;
                }
                app.flush()?;
                conn.execute_batch(
                    "CREATE OR REPLACE TABLE metric_i18n(metric VARCHAR, lang VARCHAR, label VARCHAR, short VARCHAR, description VARCHAR)",
                )?;
                let mut app = conn.appender("metric_i18n")?;
                for m in metrics {
                    for (lang, tr) in &m.i18n {
                        app.append_row(params![m.name, lang, tr.label, tr.short, tr.description])?;
                    }
                }
                app.flush()?;
                if stage.is_some() {
                    state_write(conn, "catalog_rows", rows_sig)?;
                }
            }
            tracing::info!(
                rows = count(conn, "metric_catalog")?,
                elapsed = ?t.elapsed(),
                "metric_catalog"
            );
            if metrics.is_empty() {
                return Ok((vec![], true));
            }
            let all_new = !have_state || !outputs_exist;
            if all_new || !have_state {
                conn.execute_batch(
                    "CREATE OR REPLACE TEMP TABLE _metric_new AS
                     SELECT DISTINCT match_key FROM stg_participants WHERE match_key IS NOT NULL",
                )?;
            }

            // Tables read one player at a time by the API are written sorted by player: their zone maps
            // then let a lookup skip almost every row group. A game never changes once collected: the games that
            // are new are appended, unless `stg_participants` was rebuilt.
            let t = Instant::now();
            let games_gen = versions.get("stg_participants").map_or(0, |v| v.0).to_string();
            let games_sql = "SELECT player_id, match_key, puuid, match_id, team_id, game_start, champion_id, champion_name, role, win, kills, deaths, assists, riot_id
                 FROM stg_participants";
            if all_new || state.get("player_games_gen") != Some(&games_gen) || !has_column(conn, "player_games", "player_id") {
                conn.execute_batch(&format!("CREATE OR REPLACE TABLE player_games AS {games_sql} ORDER BY player_id, game_start DESC"))
                    .context("building player_games")?;
            } else {
                conn.execute_batch(&format!(
                    "INSERT INTO player_games {games_sql} WHERE match_key IN (SELECT match_key FROM _metric_new) ORDER BY player_id, game_start DESC"
                ))
                .context("adding to player_games")?;
            }
            tracing::info!(
                rows = count(conn, "player_games")?,
                elapsed = ?t.elapsed(),
                "player_games"
            );

            let t = Instant::now();
            let mut runs = vec![];
            if all_new {
                conn.execute_batch(
                    "CREATE OR REPLACE TABLE metric_values(metric VARCHAR, player_id BIGINT, match_key BIGINT, role VARCHAR, value DOUBLE, _run BIGINT);
                     CREATE OR REPLACE TABLE metric_profile(metric VARCHAR, player_id BIGINT, role VARCHAR, value DOUBLE, games BIGINT);",
                )?;
            }
            // Metrics computed in full can give hundreds of millions of rows: a table of the database is compressed, a
            // temporary one is not (and spills whole to the temporary directory).
            let full_rows = (0..metrics.len())
                .filter(|&i| matches!(how[i], How::Full) && metrics[i].grain == Grain::Match)
                .count() as i64
                * count(conn, "player_games")?;
            let batch_kind = if full_rows > PLAYER_CHUNK_ROWS { "" } else { "TEMP " };
            conn.execute_batch(&format!(
                "DROP TABLE IF EXISTS _mv_batch; CREATE {batch_kind}TABLE _mv_batch(metric VARCHAR, player_id BIGINT, match_key BIGINT, role VARCHAR, value DOUBLE);
                 CREATE OR REPLACE TEMP TABLE _mp_batch(metric VARCHAR, player_id BIGINT, role VARCHAR, value DOUBLE, games BIGINT);"
            ))?;
            let compute = |i: usize| -> Result<Run> {
                let m = &metrics[i];
                let t = Instant::now();
                let (table, cols) = match m.grain {
                    Grain::Match => ("_mv_batch", "player_id, match_key, role, CAST(value AS DOUBLE) AS value"),
                    Grain::Player => ("_mp_batch", "player_id, role, CAST(value AS DOUBLE) AS value, CAST(games AS BIGINT) AS games"),
                };
                let n = conn
                    .execute(&format!("INSERT INTO {table} {} ORDER BY player_id", wrap(m, cols)), [])
                    .with_context(|| format!("metric {} failed", m.name))?;
                Ok(Run {
                    model: format!("metric:{}", m.name),
                    outcome: "full",
                    ms: t.elapsed().as_secs_f64() * 1000.0,
                    rows: Some(n as i64),
                })
            };
            // The games that are new: the incremental tables they read show their rows only.
            if let Some(st) = stage {
                let mut masks = Masks { stage: st, names: vec![] };
                let mut tables: BTreeSet<&str> = BTreeSet::new();
                for i in (0..metrics.len()).filter(|&i| matches!(how[i], How::New)) {
                    tables.extend(deps(i).incremental.iter().map(|(t, _)| t.as_str()));
                }
                let mut r = masks.set(conn, &tables.iter().copied().collect::<Vec<_>>());
                crate::transform::mark("metrics: new games masked");
                // One INSERT for all of them: on a hundred games, a metric is as much planning and scheduling as
                // work, and one query plans once (66 metrics: 1 s one by one, 0.25 s together).
                let new: Vec<usize> = (0..metrics.len()).filter(|&i| matches!(how[i], How::New)).collect();
                if r.is_ok() && !new.is_empty() {
                    let t = Instant::now();
                    let parts: Vec<String> = new
                        .iter()
                        .map(|&i| wrap(&metrics[i], "player_id, match_key, role, CAST(value AS DOUBLE) AS value"))
                        .collect();
                    r = conn
                        .execute(
                            &format!(
                                "INSERT INTO _mv_batch SELECT * FROM (\n{}\n) WHERE match_key IN (SELECT match_key FROM _metric_new)",
                                parts.join("\nUNION ALL\n")
                            ),
                            [],
                        )
                        .map_err(|e| culprit(conn, metrics, &new, e))
                        .map(|n| {
                            runs.push(Run {
                                model: "metrics:new_games".into(),
                                outcome: "appended",
                                ms: t.elapsed().as_secs_f64() * 1000.0,
                                rows: Some(n as i64),
                            })
                        });
                }
                masks.clear(conn);
                r?;
                crate::transform::mark("metrics: new games computed");
            }
            // Player-grain metrics on the players that moved in the tables keyed by player they read: those tables
            // show the rows of these players only.
            let players: Vec<usize> = (0..metrics.len()).filter(|&i| matches!(how[i], How::Players)).collect();
            if let (Some(st), false) = (stage, players.is_empty()) {
                let tables: BTreeSet<&str> = players
                    .iter()
                    .flat_map(|&i| deps(i).incremental.iter().filter(|(_, k)| k == "player_id").map(|(t, _)| t.as_str()))
                    .collect();
                let list = tables.iter().map(|t| lit(t)).collect::<Vec<_>>().join(", ");
                conn.execute_batch(&format!(
                    "CREATE OR REPLACE TEMP TABLE _metric_moved AS SELECT DISTINCT player_id FROM _state_moved_player_id WHERE model IN ({list})"
                ))?;
                let db = ident(&st.db_name);
                let t = Instant::now();
                let mut r = Ok(());
                for name in &tables {
                    r = conn.execute_batch(&format!(
                        "CREATE OR REPLACE TEMP VIEW {name} AS SELECT * FROM {db}.main.{name} WHERE player_id IN (SELECT player_id FROM _metric_moved)"
                    ));
                    if r.is_err() {
                        break;
                    }
                }
                let cols = "player_id, role, CAST(value AS DOUBLE) AS value, CAST(games AS BIGINT) AS games";
                let res = r.map_err(anyhow::Error::from).and_then(|_| {
                    let parts: Vec<String> = players.iter().map(|&i| wrap(&metrics[i], cols)).collect();
                    conn.execute(
                        &format!(
                            "INSERT INTO _mp_batch SELECT * FROM (\n{}\n) WHERE player_id IN (SELECT player_id FROM _metric_moved)",
                            parts.join("\nUNION ALL\n")
                        ),
                        [],
                    )
                    .with_context(|| format!("one of {} player-grain metrics failed", players.len()))
                });
                for name in &tables {
                    let _ = conn.execute_batch(&format!("DROP VIEW IF EXISTS temp.main.{name}"));
                }
                runs.push(Run {
                    model: "metrics:moved_players".into(),
                    outcome: "appended",
                    ms: t.elapsed().as_secs_f64() * 1000.0,
                    rows: Some(res? as i64),
                });
                let names = players.iter().map(|&i| lit(&metrics[i].name)).collect::<Vec<_>>().join(", ");
                conn.execute_batch(&format!(
                    "DELETE FROM metric_profile WHERE metric IN ({names}) AND player_id IN (SELECT player_id FROM _metric_moved)"
                ))?;
            }
            // A match-grain metric that only reads tables keyed by game is computed from scratch like a series of
            // passes, about `METRIC_CHUNK_GAMES` games at a time in arrival order: one query over every game ran out
            // of memory at 1,000,000 games.
            let by_games = |i: usize| {
                let d = deps(i);
                metrics[i].grain == Grain::Match
                    && !d.raw
                    && !d.incremental.is_empty()
                    && d.incremental.iter().all(|(_, k)| k == "match_key")
            };
            let full_ids: Vec<usize> = (0..metrics.len()).filter(|&i| matches!(how[i], How::Full)).collect();
            let ranges = match stage {
                // No table of games with arrival numbers (a lab without `stg_participants`): one query each.
                Some(st) if st.arrival && full_ids.iter().any(|&i| by_games(i)) => {
                    arrival_ranges(conn, st).unwrap_or_default()
                }
                _ => vec![],
            };
            let (in_chunks, at_once): (Vec<usize>, Vec<usize>) =
                full_ids.iter().partition(|&&i| ranges.len() > 1 && by_games(i));
            for &i in &at_once {
                runs.push(compute(i)?);
            }
            if let (Some(st), false) = (stage, in_chunks.is_empty()) {
                let db = ident(&st.db_name);
                let tables: BTreeSet<&str> =
                    in_chunks.iter().flat_map(|&i| deps(i).incremental.iter().map(|(t, _)| t.as_str())).collect();
                let mut ms = vec![0.0; metrics.len()];
                let mut rows = vec![0i64; metrics.len()];
                for &(lo, hi) in &ranges {
                    let mut masks = Masks { stage: st, names: vec![] };
                    let range = format!("_arrival BETWEEN {lo} AND {hi}");
                    let mut r = conn
                        .execute_batch(&format!(
                            "CREATE OR REPLACE TEMP TABLE _metric_chunk AS SELECT DISTINCT match_key FROM {db}.main.stg_participants WHERE {range}"
                        ))
                        .map_err(anyhow::Error::from);
                    for &name in &tables {
                        if r.is_ok() {
                            r = conn
                                .execute_batch(&format!(
                                    "CREATE OR REPLACE TEMP VIEW {name} AS SELECT * EXCLUDE (_arrival) FROM {db}.main.{name} WHERE {range}"
                                ))
                                .map_err(anyhow::Error::from);
                            masks.names.push(name.to_string());
                        }
                    }
                    // Each metric's rows of the chunk are written sorted by player: the batch is then a series of
                    // sorted segments, and the zone maps let each range of players written to `metric_values` skip
                    // most of it (every range read the whole batch: 350 s of 41 scans of 611 million rows at
                    // 1,000,000 games).
                    for &i in &in_chunks {
                        if r.is_err() {
                            break;
                        }
                        let t = Instant::now();
                        r = conn
                            .execute(
                                &format!(
                                    "INSERT INTO _mv_batch SELECT * FROM ({}) WHERE match_key IN (SELECT match_key FROM _metric_chunk) ORDER BY player_id",
                                    wrap(&metrics[i], "player_id, match_key, role, CAST(value AS DOUBLE) AS value")
                                ),
                                [],
                            )
                            .map(|n| rows[i] += n as i64)
                            .with_context(|| format!("metric {} failed", metrics[i].name));
                        ms[i] += t.elapsed().as_secs_f64() * 1000.0;
                    }
                    masks.clear(conn);
                    r?;
                }
                conn.execute_batch("DROP TABLE IF EXISTS _metric_chunk")?;
                for &i in &in_chunks {
                    runs.push(Run { model: format!("metric:{}", metrics[i].name), outcome: "full", ms: ms[i], rows: Some(rows[i]) });
                }
            }
            crate::transform::mark("metrics: full computed");
            let full: Vec<String> = (0..metrics.len())
                .filter(|&i| matches!(how[i], How::Full))
                .map(|i| lit(&metrics[i].name))
                .collect();
            let full_match: Vec<String> = (0..metrics.len())
                .filter(|&i| matches!(how[i], How::Full) && metrics[i].grain == Grain::Match)
                .map(|i| lit(&metrics[i].name))
                .collect();
            // Metrics that are gone from the catalog leave nothing behind.
            let catalog_sig = hex(metrics.iter().map(|m| &m.name).collect::<Vec<_>>());
            if !all_new && state.get("catalog") != Some(&catalog_sig) {
                conn.execute_batch(
                    "DELETE FROM metric_values WHERE metric NOT IN (SELECT metric FROM metric_catalog);
                     DELETE FROM metric_profile WHERE metric NOT IN (SELECT metric FROM metric_catalog);",
                )?;
            }
            if !full.is_empty() && !all_new {
                conn.execute_batch(&format!("DELETE FROM metric_profile WHERE metric IN ({});", full.join(", ")))?;
            }
            if !full_match.is_empty() && !all_new {
                conn.execute_batch(&format!("DELETE FROM metric_values WHERE metric IN ({});", full_match.join(", ")))?;
            }
            // Written sorted by player, in runs (`Runs`): the zone maps then let the API read one player's rows
            // without scanning the table.
            let mut mv_runs = Runs::load(conn, &state, "metric_values", "player_id, metric")?;
            if all_new {
                mv_runs.list.clear();
            }
            let batch = count(conn, "_mv_batch")?;
            mv_runs.append(conn, "SELECT * FROM _mv_batch", batch).context("adding to metric_values")?;
            conn.execute_batch("INSERT INTO metric_profile SELECT * FROM _mp_batch")?;
            conn.execute_batch("DROP TABLE _mv_batch; DROP TABLE _mp_batch;")?;
            crate::transform::mark("metrics: inserted");
            let n_new = how.iter().filter(|h| matches!(h, How::New)).count();
            tracing::info!(
                rows = count(conn, "metric_values")?,
                full = full.len(),
                new_metrics = n_new,
                new_games = new_matches,
                kept = metrics.len() - full.len() - n_new,
                elapsed = ?t.elapsed(),
                "metric_values"
            );
            tracing::info!(rows = count(conn, "metric_profile")?, "metric_profile");

            // The averages of a player only move with their games: unless a metric or a param changed, only the
            // players of the new games, and those with a game that left a period since the last pass, are
            // computed again. Everything ranked (references, percentiles) is computed again from the averages.
            // (The formula of the score is part of it: rows computed by another formula are not mixed with the new ones.)
            let agg_sig = hex((&vars, &catalog_sig, metrics.iter().map(|m| m.direction.as_str()).collect::<Vec<_>>(), score_sql("d", "a")));
            conn.execute_batch(&format!("SET VARIABLE pw_now = {now_us}"))?;
            let since_us: Option<i64> = state.get("agg_now").and_then(|v| v.parse().ok());
            let scope = match since_us {
                Some(prev)
                    if !all_new
                        && full.is_empty()
                        && stage.is_some()
                        && state.get("agg") == Some(&agg_sig)
                        && has_column(conn, "metric_player", "score") =>
                {
                    Some(prev)
                }
                _ => None,
            };
            let champions = ChampionMetrics { metrics: champion_list.clone(), full: stage.is_none() || state.get("pcm") != Some(&pcm_sig) };
            let mut sorted = vec![mv_runs];
            sorted.extend(aggregate(conn, &state, &periods, longest, scope, &champions)?);
            // Averages computed in full, or per champion for another list of metrics, are not mixed with a ranking
            // of the previous ones.
            let rank_now = rank_due || scope.is_none() || champions.full;
            if rank_now {
                let t = Instant::now();
                rank(conn, &periods, longest)?;
                conn.execute_batch("DROP TABLE IF EXISTS _agg_players")?;
                runs.push(Run { model: "ranking".into(), outcome: "full", ms: t.elapsed().as_secs_f64() * 1000.0, rows: Some(count(conn, "metric_reference")?) });
            } else {
                tracing::info!(
                    players = count(conn, "_agg_players")?,
                    "ranking kept until the next pass"
                );
            }
            if stage.is_some() {
                if all_new {
                    conn.execute_batch(
                        "CREATE OR REPLACE TABLE _metric_done AS SELECT DISTINCT match_key FROM stg_participants WHERE match_key IS NOT NULL",
                    )?;
                } else {
                    conn.execute_batch("INSERT INTO _metric_done SELECT match_key FROM _metric_new")?;
                }
                let mut kv: Vec<(String, String)> = (0..metrics.len())
                    .map(|i| (format!("metric:{}", metrics[i].name), sigs[i].clone()))
                    .collect();
                kv.extend(sorted.iter().map(Runs::state));
                kv.push(("player_games_gen".into(), games_gen));
                kv.push(("catalog".into(), catalog_sig));
                kv.push(("agg".into(), agg_sig));
                kv.push(("agg_now".into(), now_us.to_string()));
                if rank_now {
                    kv.push(("rank_now".into(), now_us.to_string()));
                }
                kv.push(("stage".into(), stage_sig.clone()));
                kv.push(("pcm".into(), pcm_sig.clone()));
                state_write_all(conn, &kv)?;
                // The players that moved are read: they are for the next changes only.
                if exists(conn, "_state_moved_player_id") {
                    conn.execute_batch("DELETE FROM _state_moved_player_id")?;
                }
            }
            conn.execute_batch("DROP TABLE IF EXISTS _metric_new; DROP TABLE IF EXISTS _metric_moved;")?;
            Ok((runs, rank_now))
        });
        let (runs, ranked) = res?;
        out.ranked = ranked;
        crate::transform::mark("metrics: done");
        if tracing::enabled!(tracing::Level::DEBUG) {
            for r in &runs {
                tracing::debug!(
                    model = %r.model,
                    outcome = %r.outcome,
                    ms = r.ms,
                    rows = r.rows.unwrap_or(0),
                    "trace"
                );
            }
        }
        out.runs.extend(runs);
        if metrics.is_empty() {
            return Ok(out);
        }
        out.runs.push(Run {
            model: "metrics".into(),
            outcome: "full",
            ms: started.elapsed().as_secs_f64() * 1000.0,
            rows: Some(count(conn, "metric_values")?),
        });
        Ok(out)
    })
}

/// The error of a query computing several metrics, with the name of the first one whose SQL does not bind (a typo, a
/// missing column): the error alone does not tell which file it comes from.
fn culprit(
    conn: &Connection,
    metrics: &[Metric],
    ids: &[usize],
    e: duckdb::Error,
) -> anyhow::Error {
    for &i in ids {
        let sql = wrap(
            &metrics[i],
            "player_id, match_key, role, CAST(value AS DOUBLE) AS value",
        );
        if let Err(own) = conn.prepare(&sql) {
            return anyhow::anyhow!(own).context(format!("metric {} failed", metrics[i].name));
        }
    }
    anyhow::anyhow!(e).context(format!(
        "one of {} metrics on the new games failed",
        ids.len()
    ))
}
