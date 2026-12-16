//! Ratings: a weighted mean of the oriented percentiles of a player's metrics, one file per rating
//! in `ratings/<name>.toml`. Nothing here knows what a metric means: weights, roles and champions
//! all come from the files and from the data.

use crate::{
    db::Db,
    hash::hex,
    metrics::{self, Direction, Grain, Metric, Run, PERCENTILE_SQL},
    sql::lit,
    texts::Translations,
};
use anyhow::{bail, Context, Result};
use duckdb::{params, Connection};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Instant,
};

/// Weights by metric. A rating without a role table uses `common` for every role.
#[derive(Debug, Clone, PartialEq)]
pub struct Rating {
    pub name: String,
    pub label: String,
    pub description: String,
    /// Other languages, from `i18n/<lang>.toml` (`[ratings.<name>]`), completed with the default text.
    pub i18n: BTreeMap<String, RatingText>,
    /// Weights of every role without a table of its own (0 weights already left out).
    pub common: BTreeMap<String, f64>,
    /// Effective weights of a role with its own table: `common` overridden by that table, 0 = left out.
    pub roles: BTreeMap<String, BTreeMap<String, f64>>,
}

/// The label and description of a rating in one language.
#[derive(Debug, Clone, PartialEq)]
pub struct RatingText {
    pub label: String,
    pub description: String,
}

fn weight(rating: &str, key: &str, v: &toml::Value) -> Result<f64> {
    let w = match v {
        toml::Value::Integer(i) => *i as f64,
        toml::Value::Float(f) => *f,
        other => bail!("rating {rating}: the weight of {key} must be a number, got {other}"),
    };
    if !w.is_finite() || w < 0.0 {
        bail!("rating {rating}: the weight of {key} must be 0 or more, got {w}");
    }
    Ok(w)
}

pub fn parse_rating(name: &str, text: &str, metrics: &[Metric]) -> Result<Rating> {
    let doc: toml::Table = toml::from_str(text).with_context(|| format!("rating {name}"))?;
    for key in doc.keys() {
        if key == "i18n" {
            bail!("rating {name}: translations go in i18n/<lang>.toml, under [ratings.{name}]");
        }
        if !["label", "description", "weights"].contains(&key.as_str()) {
            bail!("rating {name}: unknown key {key:?} (expected label, description, [weights])");
        }
    }
    let text_of = |key: &str| -> Result<Option<String>> {
        match doc.get(key) {
            None => Ok(None),
            Some(toml::Value::String(s)) => Ok(Some(s.clone())),
            Some(_) => bail!("rating {name}: {key} must be a string"),
        }
    };
    let Some(toml::Value::Table(weights)) = doc.get("weights") else {
        bail!("rating {name}: a [weights] table is required");
    };
    let check = |metric: &str| -> Result<()> {
        let Some(m) = metrics.iter().find(|m| m.name == metric) else {
            bail!("rating {name}: unknown metric {metric:?}");
        };
        if m.direction == Direction::None {
            bail!(
                "rating {name}: metric {metric:?} has direction none (no good side), so it cannot be part of a rating"
            );
        }
        Ok(())
    };
    let label = text_of("label")?.unwrap_or_else(|| name.to_string());
    let description = text_of("description")?.unwrap_or_default();
    let mut common = BTreeMap::new();
    let mut tables = BTreeMap::new();
    for (key, v) in weights {
        if let toml::Value::Table(t) = v {
            let mut own = BTreeMap::new();
            for (metric, w) in t {
                check(metric)?;
                own.insert(metric.clone(), weight(name, metric, w)?);
            }
            tables.insert(key.to_uppercase(), own);
        } else {
            check(key)?;
            common.insert(key.clone(), weight(name, key, v)?);
        }
    }
    let roles: BTreeMap<String, BTreeMap<String, f64>> = tables
        .into_iter()
        .map(|(role, own)| {
            let mut w = common.clone();
            w.extend(own);
            w.retain(|_, v| *v > 0.0);
            (role, w)
        })
        .collect();
    common.retain(|_, v| *v > 0.0);
    if common.is_empty() && roles.values().all(|w| w.is_empty()) {
        bail!("rating {name}: every weight is 0");
    }
    Ok(Rating {
        name: name.to_string(),
        label,
        description,
        i18n: BTreeMap::new(),
        common,
        roles,
    })
}

pub fn load(dir: &Path, metrics: &[Metric], translations: &Translations) -> Result<Vec<Rating>> {
    // Ratings weigh metrics: a lab without metrics (or a test of the transform engine alone) has none.
    if !dir.is_dir() || metrics.is_empty() {
        return Ok(vec![]);
    }
    let mut files: Vec<_> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .collect();
    files.sort();
    files
        .iter()
        .map(|p| {
            let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            let text =
                std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
            let mut r =
                parse_rating(name, &text, metrics).with_context(|| p.display().to_string())?;
            r.i18n = translations
                .iter()
                .filter_map(|(lang, l)| {
                    let t = l.ratings.get(&r.name)?;
                    let label = t.label.clone().unwrap_or_else(|| r.label.clone());
                    let description = t
                        .description
                        .clone()
                        .unwrap_or_else(|| r.description.clone());
                    Some((lang.clone(), RatingText { label, description }))
                })
                .collect();
            Ok(r)
        })
        .collect()
}

/// Every metric some rating weighs, in some role: the metrics stage averages them per champion.
pub fn weighted(ratings: &[Rating]) -> BTreeSet<String> {
    ratings
        .iter()
        .flat_map(|r| {
            r.common
                .keys()
                .chain(r.roles.values().flat_map(|w| w.keys()))
        })
        .cloned()
        .collect()
}

fn count(conn: &Connection, table: &str) -> Result<i64> {
    Ok(conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?)
}

fn tables_exist(conn: &Connection, tables: &[&str]) -> Result<bool> {
    for t in tables {
        if !crate::transform::table_exists(conn, t)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Builds `rating_catalog`, `rating_weights` and `player_rating`
/// (`rating, player_id, role, champion, period_days, games, score, raw_score, coverage`; `champion` NULL
/// = all champions) from the tables of `metrics::build`.
///
/// For every period, player of `players` and role played: the weighted mean of the player's
/// percentiles in that role (`metric_player`), and the same for every champion played at least
/// `rating_min_games` times, where the player's averages on that champion are ranked in the role's
/// `metric_reference`. A metric the player has no value for leaves the mean and the weights are
/// renormalised; under half of the weight available, there is no rating. The mean is pulled towards
/// 50 by `rating_shrink_games` games: `score = (n * raw + k * 50) / (n + k)`.
#[cfg(test)]
pub fn build(db: &Db, ratings: &[Rating]) -> Result<()> {
    build_inner(db, ratings, None)
}

/// What the ratings are computed from: the rating files and the params.
pub fn signature(ratings: &[Rating], params: &str) -> String {
    // Rating holds f64 weights, so no Hash: its Debug form is deterministic (fields and BTreeMaps ordered).
    hex(format!("{:?}", (ratings, params)))
}

/// After the metrics stage (`stage`): `build` when the players were ranked again, or when the rating files or the
/// params changed (`sig`, from `signature`); only the rows of `player_list` of the players whose averages moved when
/// they were not ranked again; nothing when nothing moved. Returns the run for the history.
pub fn build_stage(
    db: &Db,
    ratings: &[Rating],
    sig: &str,
    stage: &metrics::StageOut,
) -> Result<Run> {
    let started = Instant::now();
    let run = |outcome: &'static str, rows: Option<i64>| Run {
        model: "ratings".into(),
        outcome,
        ms: started.elapsed().as_secs_f64() * 1000.0,
        rows,
    };
    let tables = [
        "rating_catalog",
        "rating_i18n",
        "rating_weights",
        "rating_settings",
        "player_rating",
        "player_list",
        "player_champion_percentiles",
    ];
    let (built, known) = db.write(|conn| {
        metrics::state_table(conn)?;
        Ok((
            tables_exist(conn, &tables)?,
            metrics::state_read(conn).get("ratings").map(String::as_str) == Some(sig),
        ))
    })?;
    if built && known && !stage.ranked {
        if !stage.changed {
            tracing::info!("ratings: up to date");
            return Ok(run("skipped", None));
        }
        // The players' averages moved, the ranking did not: the list shows their games with the last ranking.
        let rows = db.write(|conn| {
            crate::db::transaction(conn, || {
                let filter = " AND player_id IN (SELECT player_id FROM _agg_players)";
                metrics::player_list(conn, &scores_sql(ratings, filter), true)?;
                let n = count(conn, "_agg_players")?;
                conn.execute_batch("DROP TABLE _agg_players")?;
                Ok(n)
            })
        })?;
        return Ok(run("appended", Some(rows)));
    }
    build_inner(db, ratings, Some(sig))?;
    db.write(|conn| {
        conn.execute_batch("DROP TABLE IF EXISTS _agg_players")?;
        Ok(run("full", Some(count(conn, "player_rating")?)))
    })
}

/// The scores of `player_list`: one per rating, in the order of their names, of the main role on all champions
/// (`filter`: more conditions on `player_rating`, starting with ` AND`).
fn scores_sql(ratings: &[Rating], filter: &str) -> String {
    let mut names: Vec<&str> = ratings.iter().map(|r| r.name.as_str()).collect();
    names.sort_unstable();
    if names.is_empty() {
        return metrics::NO_SCORES.to_string();
    }
    format!(
        "SELECT player_id, role, period_days, [{}] FROM player_rating WHERE champion IS NULL{filter} GROUP BY player_id, role, period_days",
        names
            .iter()
            .map(|n| format!("max(score) FILTER (WHERE rating = {})", lit(n)))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// `sig`: the signature of the rating files and the params, kept in the state with the tables.
fn build_inner(db: &Db, ratings: &[Rating], sig: Option<&str>) -> Result<()> {
    // One transaction: one commit for the whole stage, and the API sees the ratings change at once.
    db.write(|conn| crate::db::transaction(conn, || build_tables(conn, ratings, sig)))
}

fn build_tables(conn: &Connection, ratings: &[Rating], sig: Option<&str>) -> Result<()> {
    {
        let t = Instant::now();
        let state = metrics::state_read(conn);
        // The periods end where the metrics' do.
        if let Some(now) = state.get("agg_now") {
            conn.execute_batch(&format!("SET VARIABLE pw_now = {}", now.parse::<i64>()?))?;
        }
        let shrink = "CAST(coalesce(getvariable('rating_shrink_games'), 5) AS DOUBLE)";
        let min_games = "CAST(coalesce(getvariable('rating_min_games'), 3) AS BIGINT)";
        // The files as read, and the params the API needs: written again only when they changed (a table written is
        // also a table to checkpoint).
        let meta_known = sig.is_some_and(|s| state.get("ratings").map(String::as_str) == Some(s))
            && tables_exist(
                conn,
                &[
                    "rating_catalog",
                    "rating_i18n",
                    "rating_weights",
                    "rating_settings",
                ],
            )?;
        if !meta_known {
            conn.execute_batch(
                "CREATE OR REPLACE TABLE rating_catalog(rating VARCHAR, label VARCHAR, description VARCHAR);
                 CREATE OR REPLACE TABLE rating_i18n(rating VARCHAR, lang VARCHAR, label VARCHAR, description VARCHAR);
                 CREATE OR REPLACE TABLE rating_weights(rating VARCHAR, role VARCHAR, metric VARCHAR, weight DOUBLE);",
            )?;
            let mut cat = conn.appender("rating_catalog")?;
            let mut wts = conn.appender("rating_weights")?;
            let mut tr = conn.appender("rating_i18n")?;
            for r in ratings {
                cat.append_row(params![r.name, r.label, r.description])?;
                for (lang, text) in &r.i18n {
                    tr.append_row(params![r.name, lang, text.label, text.description])?;
                }
                for (metric, weight) in &r.common {
                    wts.append_row(params![r.name, None::<&str>, metric, weight])?;
                }
                for (role, w) in &r.roles {
                    for (metric, weight) in w {
                        wts.append_row(params![r.name, role, metric, weight])?;
                    }
                }
            }
            cat.flush()?;
            tr.flush()?;
            wts.flush()?;
            // the API reads these too (a `serve` process has no params of its own)
            conn.execute_batch(&format!(
                "CREATE OR REPLACE TABLE rating_settings AS SELECT {min_games} AS min_games, {shrink} AS shrink_games"
            ))?;
            if let Some(sig) = sig {
                metrics::state_write(conn, "ratings", sig)?;
            }
        }
        if !crate::transform::table_exists(conn, "metric_periods")?
            || count(conn, "metric_periods")? == 0
        {
            bail!("ratings need metric_periods: run the metrics first");
        }

        // Weights of every (rating, role) of the data: a role's own table, else the common one.
        let grain_match = Grain::Match.as_str();
        conn.execute_batch(&format!(
            "CREATE OR REPLACE TEMP TABLE _w AS
             WITH roles AS (SELECT DISTINCT role FROM metric_reference WHERE role IS NOT NULL),
             eff AS (
                 SELECT w.rating, r.role, w.metric, w.weight FROM rating_weights w JOIN roles r ON w.role = r.role
                 UNION ALL
                 SELECT w.rating, r.role, w.metric, w.weight FROM rating_weights w CROSS JOIN roles r
                 WHERE w.role IS NULL AND NOT EXISTS (SELECT 1 FROM rating_weights x WHERE x.rating = w.rating AND x.role = r.role)
             )
             SELECT e.rating, e.role, e.metric, e.weight, c.grain FROM eff e JOIN metric_catalog c USING (metric);
             CREATE OR REPLACE TEMP TABLE _wt AS
             SELECT rating, role, sum(weight) AS w_all, sum(weight) FILTER (WHERE grain = '{grain_match}') AS w_match
             FROM _w GROUP BY rating, role;"
        ))
        .context("ratings: weights")?;

        // Games of every player, role and champion ('' = the whole role) in every period, from the metrics stage.
        conn.execute_batch(
            "CREATE OR REPLACE TEMP TABLE _pn AS
             SELECT player_id, role, champion, period_days, games FROM player_champion_games
             UNION ALL
             SELECT player_id, role, '', period_days, sum(games)::BIGINT FROM player_champion_games GROUP BY player_id, role, period_days;",
        )
        .context("ratings: games per champion")?;
        tracing::info!(elapsed = ?t.elapsed(), "ratings: games");

        // The champion's averages of the weighted metrics come from the metrics stage (`player_champion_metric`, the
        // champions with enough games in the period), which computes them again for the players of the new games
        // only: averaging every player's games at every pass cost as much as `metric_values`.
        let t = Instant::now();
        conn.execute_batch(&format!(
            "CREATE OR REPLACE TEMP TABLE _cscore AS
             SELECT c.metric, c.player_id, c.role, c.champion, c.period_days, c.games, {} AS score
             FROM player_champion_metric c JOIN metric_catalog m USING (metric)
             WHERE (c.metric IN (SELECT metric FROM _w WHERE grain = '{grain_match}') OR m.featured) AND c.games >= {min_games};",
            metrics::score_sql("m.direction", "c.avg_value")
        ))
        .context("ratings: champion scores")?;
        tracing::info!(elapsed = ?t.elapsed(), "ratings: champion averages");
        crate::transform::mark("ratings: champion scores");
        conn.execute_batch(&format!(
            "CREATE OR REPLACE TEMP TABLE _pct AS
             SELECT a.metric, a.player_id, a.role, a.champion, a.period_days, a.games, {PERCENTILE_SQL} AS pct
             FROM (
                 SELECT c.*, g.grp FROM _cscore c
                 LEFT JOIN (SELECT metric, role, period_days, grp FROM metric_reference WHERE score = '-infinity'::DOUBLE) g
                     USING (metric, role, period_days)
             ) a
             ASOF LEFT JOIN (SELECT grp, score, below, equal, total FROM metric_reference) r
                 ON a.grp = r.grp AND a.score >= r.score
             UNION ALL
             SELECT n.metric, pc.player_id, pc.role, '', pc.period_days, NULL, pc.tenths[n.pos] / 10
             FROM player_percentiles pc,
                 (SELECT metric, row_number() OVER (ORDER BY metric) AS pos FROM metric_catalog) n
             WHERE n.metric IN (SELECT metric FROM _w);"
        ))
        .context("ratings: percentiles")?;
        tracing::info!(elapsed = ?t.elapsed(), "ratings: percentiles");

        // The percentiles of the featured metrics on each champion, for the player sheet's champion pool: ranked here
        // with the others, they are a lookup for the API (an ASOF join on the role's reference cost it 40 to 80 ms
        // at 1,000,000 games). Written as they come: a scan of the player's key is a few milliseconds, and a sorted
        // or grouped table cost seconds per pass.
        let t = Instant::now();
        conn.execute_batch(
            "CREATE OR REPLACE TABLE player_champion_percentiles AS
             SELECT x.player_id, x.role, x.period_days, x.champion, x.games, x.metric, x.pct AS percentile
             FROM _pct x JOIN metric_catalog c USING (metric)
             WHERE x.champion <> '' AND c.featured AND c.grain = 'match';",
        )
        .context("ratings: champion percentiles")?;
        tracing::info!(elapsed = ?t.elapsed(), "player_champion_percentiles");

        let t = Instant::now();
        conn.execute_batch(&format!(
            "CREATE OR REPLACE TABLE player_rating AS
             WITH s AS (
                 SELECT w.rating, x.player_id, x.role, x.champion, x.period_days, n.games,
                     -- rounded like a score (`metrics::score_sql`): the last bits of a sum follow the order it was made in
                     round(sum(w.weight * x.pct) / sum(w.weight), 9) AS raw,
                     round(sum(w.weight) / CASE WHEN x.champion = '' THEN t.w_all ELSE t.w_match END, 9) AS coverage
                 FROM _pct x
                 JOIN _w w ON w.role = x.role AND w.metric = x.metric
                 JOIN _wt t ON t.rating = w.rating AND t.role = w.role
                 JOIN _pn n ON n.player_id = x.player_id AND n.role = x.role AND n.champion = x.champion AND n.period_days = x.period_days
                 WHERE x.pct IS NOT NULL
                 GROUP BY w.rating, x.player_id, x.role, x.champion, x.period_days, n.games, t.w_all, t.w_match
             )
             SELECT rating, player_id, role, NULLIF(champion, '') AS champion, period_days, games,
                 round((games * raw + {shrink} * 50) / (games + {shrink}), 1) AS score,
                 round(raw, 1) AS raw_score, round(coverage, 3) AS coverage
             FROM s WHERE coverage >= 0.5 AND games >= {min_games}
             ORDER BY player_id, rating, period_days, champion;
             DROP TABLE _w; DROP TABLE _wt; DROP TABLE _pn; DROP TABLE _cscore; DROP TABLE _pct;"
        ))
        .context("ratings: scores")?;
        tracing::info!(
            rows = count(conn, "player_rating")?,
            elapsed = ?t.elapsed(),
            "player_rating"
        );
        metrics::player_list(conn, &scores_sql(ratings, ""), false)
            .context("ratings: list of players")?;
        Ok(())
    }
}

#[cfg(test)]
pub mod fixture {
    use super::*;
    use crate::metrics::{fixture, parse_metric};

    /// The metrics of the metrics fixture, as the loader sees them.
    pub fn metrics() -> Vec<Metric> {
        let h =
            |name: &str, header: &str| parse_metric(name, &format!("{header}\nSELECT 1")).unwrap();
        vec![
            h("m", ""),
            h("l", "-- direction: lower"),
            h("p", "-- grain: player\n-- direction: none"),
            h("q", ""),
        ]
    }

    pub fn rating(name: &str, toml: &str) -> Rating {
        parse_rating(name, toml, &metrics()).unwrap()
    }

    /// The metrics fixture plus metric `q` (a: 5, b: 1 in match m1, c: none), then the given ratings.
    pub fn db(ratings: &[Rating]) -> Db {
        let db = fixture::db();
        db.read(|c| {
            Ok(c.execute_batch(
                "SET VARIABLE rating_min_games = 2; SET VARIABLE rating_shrink_games = 5",
            )?)
        })
        .unwrap();
        crate::metrics::build_rated(
            &db,
            &[
                parse_metric("m", "-- category: combat\n-- featured: true\nSELECT pw_player_id(puuid) AS player_id, pw_match_key(match_id) AS match_key, role, value FROM (VALUES ('a','EUW1_1','JUNGLE',10.0),('b','EUW1_1','JUNGLE',1.0),('a','EUW1_2','JUNGLE',20.0),('b','EUW1_2','JUNGLE',3.0),('a','EUW1_3','JUNGLE',40.0),('b','EUW1_4','JUNGLE',100.0),('c','EUW1_4','JUNGLE',5.0),('c','EUW1_5','JUNGLE',7.0)) t(puuid, match_id, role, value)").unwrap(),
                parse_metric("l", "-- direction: lower\nSELECT pw_player_id(puuid) AS player_id, pw_match_key(match_id) AS match_key, role, value FROM (VALUES ('a','EUW1_1','JUNGLE',10.0),('b','EUW1_1','JUNGLE',1.0),('a','EUW1_2','JUNGLE',20.0),('b','EUW1_2','JUNGLE',3.0),('a','EUW1_3','JUNGLE',40.0),('b','EUW1_4','JUNGLE',100.0),('c','EUW1_4','JUNGLE',5.0),('c','EUW1_5','JUNGLE',7.0)) t(puuid, match_id, role, value)").unwrap(),
                parse_metric("p", "-- grain: player\n-- direction: none\nSELECT pw_player_id(puuid) AS player_id, role, value, games FROM (VALUES ('a','JUNGLE',0.2,5),('b','JUNGLE',0.6,3)) t(puuid, role, value, games)").unwrap(),
                parse_metric("q", "SELECT pw_player_id(puuid) AS player_id, pw_match_key(match_id) AS match_key, role, value FROM (VALUES ('a','EUW1_1','JUNGLE',5.0),('b','EUW1_1','JUNGLE',1.0)) t(puuid, match_id, role, value)").unwrap(),
            ],
            ratings,
        )
        .unwrap();
        build(&db, ratings).unwrap();
        db
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::*;
    use super::*;

    fn w(pairs: &[(&str, f64)]) -> BTreeMap<String, f64> {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    #[test]
    fn reads_common_weights_and_role_overrides() {
        let r = rating(
            "r",
            "label = \"R\"\ndescription = \"d\"\n[weights]\nm = 2\nl = 1\n[weights.jungle]\nq = 3\nl = 0\n[weights.TOP]\nm = 0.5\n",
        );
        assert_eq!((r.label.as_str(), r.description.as_str()), ("R", "d"));
        assert_eq!(r.common, w(&[("m", 2.0), ("l", 1.0)]));
        // a role's table overrides the common weights metric by metric, 0 leaves one out
        assert_eq!(r.roles["JUNGLE"], w(&[("m", 2.0), ("q", 3.0)]));
        assert_eq!(r.roles["TOP"], w(&[("m", 0.5), ("l", 1.0)]));
        let d = rating("d", "[weights]\nm = 1");
        assert_eq!((d.label.as_str(), d.description.as_str()), ("d", ""));
    }

    #[test]
    fn refuses_bad_files() {
        let err = |toml: &str| parse_rating("r", toml, &metrics()).unwrap_err().to_string();
        assert!(
            err("[weights]\np = 1").contains("direction none"),
            "{}",
            err("[weights]\np = 1")
        );
        assert!(err("[weights]\nzzz = 1").contains("unknown metric"));
        assert!(err("[weights.JUNGLE]\nzzz = 1").contains("unknown metric"));
        assert!(err("[weights]\nm = -1").contains("0 or more"));
        assert!(err("[weights]\nm = \"x\"").contains("number"));
        assert!(err("[weights]\nm = 0").contains("every weight is 0"));
        assert!(err("label = \"x\"").contains("[weights]"));
        assert!(err("labell = \"x\"\n[weights]\nm = 1").contains("unknown key"));
        assert!(err("[weights\nm = 1").contains("rating r"));
    }

    #[test]
    fn every_rating_file_is_valid() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (metrics, _, translations) =
            crate::metrics::load_catalog(&root.join("metrics")).unwrap();
        let ratings = load(&root.join("ratings"), &metrics, &translations).unwrap();
        assert!(ratings.iter().any(|r| r.name == "overall"));
        for r in &ratings {
            assert!(
                !r.label.is_empty() && !r.description.is_empty(),
                "{}",
                r.name
            );
            // a rating without a role of its own for the five roles of the game must still rate every role
            assert!(!r.common.is_empty(), "{} has no common weights", r.name);
        }
    }

    #[test]
    fn rating_texts_in_other_languages() {
        let dir =
            std::env::temp_dir().join(format!("pinkward-rating-texts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("r.toml"),
            "label = \"R\"\ndescription = \"d\"\n[weights]\nm = 1\n",
        )
        .unwrap();
        let translations = BTreeMap::from([(
            "fr".to_string(),
            toml::from_str("[ratings.r]\nlabel = \"Note\"\n").unwrap(),
        )]);
        let r = load(&dir, &metrics(), &translations).unwrap().remove(0);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            r.i18n["fr"],
            RatingText {
                label: "Note".into(),
                description: "d".into()
            }
        );
        let bad = |t: &str| parse_rating("r", t, &metrics()).unwrap_err().to_string();
        assert!(bad("[i18n.fr]\nlabel = \"x\"\n[weights]\nm = 1").contains("i18n/<lang>.toml"));
    }

    fn get(db: &Db, sql: &str) -> Option<f64> {
        db.read(|c| Ok(c.query_row(sql, [], |r| r.get::<_, Option<f64>>(0))?))
            .unwrap()
    }

    fn score(
        db: &Db,
        rating: &str,
        puuid: &str,
        champion: Option<&str>,
        period: u32,
    ) -> Option<f64> {
        let champion = champion.map_or("champion IS NULL".to_string(), |c| {
            format!("champion = '{c}'")
        });
        get(
            db,
            &format!("SELECT max(score) FROM player_rating WHERE rating = '{rating}' AND player_id = pw_player_id('{puuid}') AND {champion} AND period_days = {period}"),
        )
    }

    fn close(a: Option<f64>, b: f64) {
        assert!(a.is_some_and(|a| (a - b).abs() < 0.15), "{a:?} != {b}");
    }

    #[test]
    fn weighted_mean_and_shrinkage() {
        // m is higher-is-better, l lower-is-better on the same values: percentiles 50/83.3/16.7 and 50/16.7/83.3 (a, b, c)
        let db = db(&[rating("r", "[weights]\nm = 3\nl = 1")]);
        let raw = |p: &str| {
            get(&db, &format!("SELECT max(raw_score) FROM player_rating WHERE player_id = pw_player_id('{p}') AND champion IS NULL AND period_days = 30")).unwrap()
        };
        close(Some(raw("a")), 50.0);
        close(Some(raw("b")), 66.7);
        close(Some(raw("c")), 33.3);
        // 3 games for a and b, 2 for c, k = 5: pulled towards 50
        close(score(&db, "r", "a", None, 30), 50.0);
        close(score(&db, "r", "b", None, 30), (3.0 * 66.67 + 250.0) / 8.0);
        close(score(&db, "r", "c", None, 30), (2.0 * 33.33 + 250.0) / 7.0);
        assert_eq!(get(&db, "SELECT games::DOUBLE FROM player_rating WHERE player_id = pw_player_id('b') AND champion IS NULL AND period_days = 30"), Some(3.0));
        assert_eq!(
            get(&db, "SELECT max(coverage) FROM player_rating"),
            Some(1.0)
        );
        // the 7-day period holds a and b only, in their own reference of two players
        assert!(score(&db, "r", "c", None, 7).is_none());
        assert!(score(&db, "r", "a", None, 7).is_some());
        // the catalog and the weights are in the database
        assert_eq!(
            get(
                &db,
                "SELECT count(*)::DOUBLE FROM rating_catalog WHERE rating = 'r'"
            ),
            Some(1.0)
        );
        assert_eq!(
            get(
                &db,
                "SELECT sum(weight) FROM rating_weights WHERE rating = 'r' AND role IS NULL"
            ),
            Some(4.0)
        );
    }

    #[test]
    fn missing_metrics_leave_the_mean_and_half_the_weight_is_needed() {
        // q exists for a and b only
        let db = db(&[
            rating("half", "[weights]\nm = 1\nq = 1"),
            rating("third", "[weights]\nm = 1\nq = 2"),
        ]);
        let raw = |r: &str, p: &str| {
            get(&db, &format!("SELECT max(raw_score) FROM player_rating WHERE rating = '{r}' AND player_id = pw_player_id('{p}') AND champion IS NULL AND period_days = 30"))
        };
        // a: m 50, q 75 (a, b in the reference of q: 75 and 25)
        close(raw("half", "a"), 62.5);
        close(raw("half", "b"), 54.2);
        // c has no q: the mean is its m alone (16.7), with exactly half of the weight
        close(raw("half", "c"), 16.7);
        assert_eq!(get(&db, "SELECT coverage FROM player_rating WHERE rating = 'half' AND player_id = pw_player_id('c') AND champion IS NULL AND period_days = 30"), Some(0.5));
        // a third of the weight: no rating
        assert!(raw("third", "c").is_none());
        assert!(raw("third", "a").is_some());
    }

    #[test]
    fn role_table_replaces_the_weights_of_that_role() {
        let db = db(&[rating(
            "r",
            "[weights]\nm = 1\n[weights.JUNGLE]\nl = 1\nm = 0",
        )]);
        // jungle: only l, whose percentiles are 50, 16.7 and 83.3 (a, b, c)
        let raw = |p: &str| {
            get(&db, &format!("SELECT max(raw_score) FROM player_rating WHERE player_id = pw_player_id('{p}') AND champion IS NULL AND period_days = 30")).unwrap()
        };
        close(Some(raw("a")), 50.0);
        close(Some(raw("b")), 16.7);
        close(Some(raw("c")), 83.3);
    }

    #[test]
    fn rating_per_champion() {
        let db = db(&[rating("r", "[weights]\nm = 1\nq = 1")]);
        // a on Nidalee: games 10 and 20 (average 15) ranked in the role's reference 6, 23.3, 34.7: 33.3
        // q does not exist on Nidalee for a (m1 is Nidalee: 5; in the reference of q 5 > 1: 75)
        let champion = |p: &str, c: &str, period: u32| {
            get(&db, &format!("SELECT max(raw_score) FROM player_rating WHERE player_id = pw_player_id('{p}') AND champion = '{c}' AND period_days = {period}"))
        };
        close(champion("a", "Nidalee", 30), (33.3 + 75.0) / 2.0);
        assert_eq!(get(&db, "SELECT games::DOUBLE FROM player_rating WHERE player_id = pw_player_id('a') AND champion = 'Nidalee' AND period_days = 30"), Some(2.0));
        close(
            score(&db, "r", "a", Some("Nidalee"), 30),
            (2.0 * 54.15 + 250.0) / 7.0,
        );
        // Lee Sin once only: under rating_min_games = 2
        assert!(champion("a", "Lee Sin", 30).is_none());
        assert!(champion("b", "Lee Sin", 30).is_none());
        // c on Nidalee: average 6, q missing: m alone at exactly half of the weight
        close(champion("c", "Nidalee", 30), 16.7);
        // the role rating is still there, next to the champions
        assert!(score(&db, "r", "a", None, 30).is_some());
        // 7 days: a played Nidalee twice, b too
        assert!(champion("a", "Nidalee", 7).is_some() && champion("b", "Nidalee", 7).is_some());
        assert!(champion("c", "Nidalee", 7).is_none());
    }

    #[test]
    fn no_ratings_gives_empty_tables() {
        let db = db(&[]);
        assert_eq!(
            get(&db, "SELECT count(*)::DOUBLE FROM player_rating"),
            Some(0.0)
        );
        assert_eq!(
            get(&db, "SELECT count(*)::DOUBLE FROM rating_catalog"),
            Some(0.0)
        );
    }
}
