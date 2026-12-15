use crate::{
    config::Config,
    db::{Db, Readers},
    metrics::{since, PERCENTILE_SQL},
};
use anyhow::Result;
use axum::{
    body::{to_bytes, Body, Bytes},
    extract::{MatchedPath, Path, Query, Request, State},
    http::{
        header::{
            HeaderValue, AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH,
            WWW_AUTHENTICATE,
        },
        StatusCode,
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use duckdb::{params, params_from_iter, Connection};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, OnceLock},
    time::Instant,
};
use tower_http::services::{ServeDir, ServeFile};

/// Connections reading in parallel: the API answers several requests at once while the writer keeps its own.
const READERS: usize = 6;

pub async fn run(cfg: Config, db: Db) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(&cfg.serve.addr).await?;
    tracing::info!("serving on {}", listener.local_addr()?);
    axum::serve(listener, router(Readers::new(&db, READERS)?)).await?;
    Ok(())
}

/// What the handlers share: the reader connections and what is known of the schema.
pub struct Api {
    readers: Arc<Readers>,
    catalog: Mutex<Option<(u64, Arc<Catalog>)>>,
    /// Answers already given, good while the data version they were computed at is the current one.
    answers: Mutex<Answers>,
    /// Tells this run's ETags from the previous run's (the version counter restarts at 0).
    boot: u128,
}

#[derive(Default)]
struct Answers {
    by_url: HashMap<String, (u64, Bytes)>,
    bytes: usize,
}

/// Past this many bytes of answers, the cache starts over.
const ANSWERS_MAX: usize = 32 << 20;

type Shared = Arc<Api>;

pub fn router(readers: Arc<Readers>) -> Router {
    let db = Arc::new(Api {
        readers,
        catalog: Mutex::new(None),
        answers: Mutex::new(Answers::default()),
        boot: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    });
    let mut app = Router::new()
        .route("/api/health", get(health))
        .route("/api/players", get(players))
        .route("/api/players/{puuid}", get(player))
        .route("/api/players/{puuid}/champions", get(player_champions))
        .route("/api/players/{puuid}/duos", get(player_duos))
        .route(
            "/api/players/{puuid}/rank-history",
            get(player_rank_history),
        )
        .route("/api/champions", get(champion_list))
        .route("/api/metrics", get(metrics))
        .route("/api/ratings", get(ratings))
        .layer(middleware::from_fn_with_state(db.clone(), server_timing))
        .with_state(db);
    let dist = std::path::Path::new("web/dist");
    if dist.is_dir() {
        app = app.fallback_service(
            ServeDir::new(dist).fallback(ServeFile::new(dist.join("index.html"))),
        );
    }
    if let Some(password) = std::env::var("PINKWARD_PASSWORD")
        .ok()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
    {
        app = app.layer(middleware::from_fn(move |req: Request, next: Next| {
            let password = password.clone();
            async move { basic_auth(req, next, &password).await }
        }));
    }
    app
}

/// Optional shared-password access (`PINKWARD_PASSWORD`, off by default): HTTP Basic authentication, any user name,
/// the password is the shared one.
async fn basic_auth(req: Request, next: Next, password: &str) -> Response {
    if let Some(header) = req
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Basic "))
        .and_then(|v| base64_decode(v.trim()))
    {
        let decoded = String::from_utf8_lossy(&header);
        let given = match decoded.split_once(':') {
            Some((_, p)) => p,
            None => decoded.as_ref(),
        };
        if constant_time_eq(given.as_bytes(), password.as_bytes()) {
            return next.run(req).await;
        }
    }
    let mut res = (
        StatusCode::UNAUTHORIZED,
        [(
            WWW_AUTHENTICATE,
            "Basic realm=\"Pinkward\", charset=\"UTF-8\"",
        )],
        "authentication required\n",
    )
        .into_response();
    res.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut d = 0u8;
    for (x, y) in a.iter().zip(b) {
        d |= x ^ y;
    }
    d == 0
}

/// A request the client got wrong (unknown period or sort): answered with a 400.
#[derive(Debug)]
struct BadRequest(String);

impl std::fmt::Display for BadRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BadRequest {}

struct AppError(anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for AppError {
    fn from(e: E) -> Self {
        AppError(e.into())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        if let Some(bad) = self.0.downcast_ref::<BadRequest>() {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": bad.0 }))).into_response();
        }
        tracing::error!("request failed: {:#}", self.0);
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("{:#}", self.0) })),
        )
            .into_response()
    }
}

thread_local! {
    /// What the request running on this thread has spent in SQL: `(what, ms)`, in order.
    static SPANS: RefCell<Vec<(String, f64)>> = const { RefCell::new(Vec::new()) };
}

fn span(what: impl Into<String>, started: Instant) {
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let what = what.into();
    tracing::debug!("{ms:.1} ms: {what}");
    SPANS.with(|s| s.borrow_mut().push((what, ms)));
}

/// A response body with the SQL time it took, answered as `Server-Timing`.
struct Timed<T>(T, Vec<(String, f64)>);

impl<T: IntoResponse> IntoResponse for Timed<T> {
    fn into_response(self) -> Response {
        let mut res = self.0.into_response();
        // `q<i>;desc="<table or step>";dur=<ms>`: readable in the browser's network panel and from the front.
        let header = self
            .1
            .iter()
            .enumerate()
            .map(|(i, (what, ms))| format!("q{i};desc=\"{what}\";dur={ms:.1}"))
            .collect::<Vec<_>>()
            .join(", ");
        if let Ok(v) = HeaderValue::from_str(&header) {
            res.headers_mut().insert("server-timing", v);
        }
        res
    }
}

impl<T> Timed<T> {
    fn json(self) -> Timed<Json<T>> {
        Timed(Json(self.0), self.1)
    }
}

/// Runs `f` on a reader connection, off the async threads, and returns its result with the SQL spans.
async fn blocking<T: Send + 'static>(
    api: Shared,
    f: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
) -> Result<Timed<T>, AppError> {
    Ok(tokio::task::spawn_blocking(move || {
        SPANS.with(|s| s.borrow_mut().clear());
        let waited = Instant::now();
        let value = api.readers.with(|c| {
            span("wait", waited);
            // read before loading: a change in between only costs one more load
            let version = api.readers.data_version();
            let cached = api
                .catalog
                .lock()
                .expect("catalog poisoned")
                .clone()
                .filter(|(v, _)| *v == version);
            let catalog = match cached {
                Some((_, catalog)) => catalog,
                None => {
                    let t = Instant::now();
                    let catalog = Arc::new(Catalog::load(c)?);
                    span("catalog", t);
                    *api.catalog.lock().expect("catalog poisoned") =
                        Some((version, catalog.clone()));
                    catalog
                }
            };
            CATALOG.with(|k| *k.borrow_mut() = Some(catalog));
            let out = f(c);
            CATALOG.with(|k| *k.borrow_mut() = None);
            out
        });
        let spans = SPANS.with(|s| std::mem::take(&mut *s.borrow_mut()));
        value.map(|v| Timed(v, spans))
    })
    .await??)
}

/// Per route: the total time in the log and in `Server-Timing` (next to the SQL spans), and the answers kept while
/// the data has not changed (`ETag`: the browser's `If-None-Match` is answered without any query).
async fn server_timing(State(api): State<Shared>, req: Request, next: Next) -> Response {
    let started = Instant::now();
    let path = req.uri().path();
    let cacheable = path.starts_with("/api/") && path != "/api/health";
    let route = req
        .extensions()
        .get::<MatchedPath>()
        .map_or_else(|| path.to_string(), |m| m.as_str().to_string());
    let url = req.uri().to_string();
    // read before computing: a change in between leaves the answer tagged with the older version
    let version = api.readers.data_version();
    let etag = format!("\"{:x}-{version}\"", api.boot);
    let mut served = "";
    let mut res = if cacheable
        && req
            .headers()
            .get(IF_NONE_MATCH)
            .is_some_and(|v| v.as_bytes() == etag.as_bytes())
    {
        served = "not-modified";
        StatusCode::NOT_MODIFIED.into_response()
    } else if let Some(body) = cacheable
        .then(|| {
            let answers = api.answers.lock().expect("answers poisoned");
            answers
                .by_url
                .get(&url)
                .filter(|(v, _)| *v == version)
                .map(|(_, b)| b.clone())
        })
        .flatten()
    {
        served = "cache";
        ([(CONTENT_TYPE, "application/json")], body).into_response()
    } else {
        let res = next.run(req).await;
        if cacheable && res.status() == StatusCode::OK {
            let (parts, body) = res.into_parts();
            match to_bytes(body, ANSWERS_MAX).await {
                Ok(bytes) => {
                    let mut answers = api.answers.lock().expect("answers poisoned");
                    if answers.bytes + bytes.len() > ANSWERS_MAX {
                        *answers = Answers::default();
                    }
                    answers.bytes += bytes.len();
                    answers.by_url.insert(url, (version, bytes.clone()));
                    Response::from_parts(parts, Body::from(bytes))
                }
                Err(_) => Response::from_parts(parts, Body::empty()),
            }
        } else {
            res
        }
    };
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    if path_is_api(&route) {
        let status = res.status().as_u16();
        tracing::info!("{route} {status} {ms:.1} ms {served}");
        let mut total = format!("total;dur={ms:.1}");
        if !served.is_empty() {
            total = format!("{served};dur=0, {total}");
        }
        if let Ok(v) = HeaderValue::from_str(&total) {
            res.headers_mut().append("server-timing", v);
        }
        if cacheable && (status == 200 || status == 304) {
            if let Ok(v) = HeaderValue::from_str(&etag) {
                res.headers_mut().insert(ETAG, v);
            }
            res.headers_mut()
                .insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        }
    }
    res
}

fn path_is_api(route: &str) -> bool {
    route.starts_with("/api/")
}

async fn health() -> Json<Value> {
    let mut report = crate::health::report();
    report["riot_key"] = json!(crate::riot::key_health());
    Json(report)
}

#[derive(Debug, Default, Deserialize)]
pub struct PeriodQuery {
    period: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct PlayersQuery {
    period: Option<String>,
    role: Option<String>,
    q: Option<String>,
    tracked: Option<String>,
    sort: Option<String>,
    dir: Option<String>,
    limit: Option<String>,
    offset: Option<String>,
    champion: Option<String>,
    tier: Option<String>,
    lp_min: Option<String>,
    lp_max: Option<String>,
    /// Comma-separated puuids: only these players (a watchlist). Present but empty: no player.
    ids: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ChampionsQuery {
    period: Option<String>,
    role: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct DetailQuery {
    period: Option<String>,
    role: Option<String>,
    champion: Option<String>,
}

async fn players(
    State(db): State<Shared>,
    Query(q): Query<PlayersQuery>,
) -> Result<Timed<Json<Value>>, AppError> {
    Ok(blocking(db, move |c| players_page(c, &q)).await?.json())
}

async fn champion_list(
    State(db): State<Shared>,
    Query(q): Query<ChampionsQuery>,
) -> Result<Timed<Json<Value>>, AppError> {
    Ok(blocking(db, move |c| champions_played(c, &q)).await?.json())
}

async fn metrics(State(db): State<Shared>) -> Result<Timed<Json<Value>>, AppError> {
    Ok(blocking(db, metric_catalog).await?.json())
}

async fn ratings(State(db): State<Shared>) -> Result<Timed<Json<Value>>, AppError> {
    Ok(blocking(db, rating_catalog).await?.json())
}

async fn player(
    State(db): State<Shared>,
    Path(puuid): Path<String>,
    Query(q): Query<DetailQuery>,
) -> Result<Timed<Response>, AppError> {
    let Timed(found, spans) = blocking(db, move |c| player_detail_with(c, &puuid, &q)).await?;
    let res = match found {
        Some(v) => Json(v).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "unknown player" })),
        )
            .into_response(),
    };
    Ok(Timed(res, spans))
}

async fn player_champions(
    State(db): State<Shared>,
    Path(puuid): Path<String>,
    Query(q): Query<PeriodQuery>,
) -> Result<Timed<Json<Value>>, AppError> {
    Ok(blocking(db, move |c| {
        let per = period(c, q.period.as_deref())?;
        champions(c, &puuid, per, None)
    })
    .await?
    .json())
}

async fn player_duos(
    State(db): State<Shared>,
    Path(puuid): Path<String>,
    Query(q): Query<PeriodQuery>,
) -> Result<Timed<Json<Value>>, AppError> {
    Ok(blocking(db, move |c| {
        let per = period(c, q.period.as_deref())?;
        duos(c, &puuid, per)
    })
    .await?
    .json())
}

async fn player_rank_history(
    State(db): State<Shared>,
    Path(puuid): Path<String>,
    Query(q): Query<PeriodQuery>,
) -> Result<Timed<Json<Value>>, AppError> {
    Ok(blocking(db, move |c| {
        let per = period(c, q.period.as_deref())?;
        rank_history(c, &puuid, per)
    })
    .await?
    .json())
}

thread_local! {
    /// The schema as the request on this thread sees it (set by `blocking`; without it, loaded on each use).
    static CATALOG: RefCell<Option<Arc<Catalog>>> = const { RefCell::new(None) };
}

/// What the routes keep asking the database about itself: it only changes when the transform has run.
struct Catalog {
    tables: HashSet<String>,
    /// `(metric, player grain)`, by metric name.
    metrics: Vec<(String, bool)>,
    /// The match-grain `featured` metrics, sorted by name.
    featured: Vec<String>,
    /// Rating names, the default one first (`overall` if there is one).
    ratings: Vec<String>,
    periods: Vec<u32>,
    rating_min_games: i64,
    metrics_json: OnceLock<Value>,
    ratings_json: OnceLock<Value>,
}

impl Catalog {
    fn load(conn: &Connection) -> Result<Self> {
        let rows = |sql: &str| -> Result<Vec<String>> {
            let mut stmt = conn.prepare(sql)?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<_, _>>()?;
            Ok(rows)
        };
        let tables: HashSet<String> = rows("SELECT table_name FROM duckdb_tables()")?
            .into_iter()
            .collect();
        let has = |t: &str| tables.contains(t);
        let metrics = if has("metric_catalog") {
            rows("SELECT metric || chr(9) || (grain = 'player')::VARCHAR FROM metric_catalog ORDER BY metric")?
                .into_iter()
                .map(|r| {
                    let (m, g) = r.split_once('\t').unwrap_or((&r, "false"));
                    (m.to_string(), g == "true")
                })
                .collect()
        } else {
            vec![]
        };
        let featured = if has("metric_catalog") {
            rows("SELECT metric FROM metric_catalog WHERE featured AND grain = 'match' ORDER BY metric")?
        } else {
            vec![]
        };
        let ratings = if has("rating_catalog") {
            rows("SELECT rating FROM rating_catalog ORDER BY rating = 'overall' DESC, rating")?
        } else {
            vec![]
        };
        let periods = if has("metric_periods") {
            let mut stmt =
                conn.prepare("SELECT period_days FROM metric_periods ORDER BY period_days")?;
            let all = stmt
                .query_map([], |r| r.get::<_, u32>(0))?
                .collect::<Result<_, _>>()?;
            all
        } else {
            vec![]
        };
        let rating_min_games = if has("rating_settings") {
            conn.query_row("SELECT min_games FROM rating_settings", [], |r| r.get(0))?
        } else {
            3
        };
        Ok(Catalog {
            tables,
            metrics,
            featured,
            ratings,
            periods,
            rating_min_games,
            metrics_json: OnceLock::new(),
            ratings_json: OnceLock::new(),
        })
    }
}

fn catalog(conn: &Connection) -> Result<Arc<Catalog>> {
    match CATALOG.with(|k| k.borrow().clone()) {
        Some(c) => Ok(c),
        None => Ok(Arc::new(Catalog::load(conn)?)),
    }
}

fn has_table(conn: &Connection, name: &str) -> Result<bool> {
    Ok(catalog(conn)?.tables.contains(name))
}

/// Runs `sql` and returns each row as a JSON object.
fn query_json(conn: &Connection, sql: &str, args: &[String]) -> Result<Vec<Value>> {
    let t = Instant::now();
    let mut stmt = conn.prepare(&format!("SELECT to_json(t)::VARCHAR FROM ({sql}) t"))?;
    let rows = stmt.query_map(params_from_iter(args.iter()), |r| r.get::<_, String>(0))?;
    let out = rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect();
    span(describe(sql), t);
    out
}

/// A short label for a query in logs and `Server-Timing`: the first table it reads.
fn describe(sql: &str) -> String {
    let mut words = sql.split_whitespace();
    while let Some(w) = words.next() {
        if w.eq_ignore_ascii_case("from") {
            if let Some(t) = words.next() {
                return t
                    .trim_matches(|c| c == '(' || c == ')' || c == ',')
                    .to_string();
            }
        }
    }
    sql.split_whitespace().take(3).collect::<Vec<_>>().join(" ")
}

fn lit(s: &str) -> String {
    s.replace('\'', "''")
}

fn nonempty(s: &Option<String>) -> Option<&str> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

/// A window of the precomputed periods (`metric_periods`); `longest` has no lower bound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Period {
    pub days: u32,
    pub longest: u32,
}

impl Period {
    fn since(&self, col: &str) -> String {
        since(col, self.days, self.longest)
    }
}

/// The requested period (default: the longest). Without computed metrics, a period with no bound.
fn period(conn: &Connection, requested: Option<&str>) -> Result<Period> {
    let requested = requested.map(str::trim).filter(|s| !s.is_empty());
    let cat = catalog(conn)?;
    let all = &cat.periods;
    let Some(&longest) = all.last() else {
        return Ok(Period {
            days: 0,
            longest: 0,
        });
    };
    let days = match requested {
        None => longest,
        Some(s) => s
            .parse::<u32>()
            .ok()
            .filter(|d| all.contains(d))
            .ok_or_else(|| BadRequest(format!("unknown period {s:?}, expected one of {all:?}")))?,
    };
    Ok(Period { days, longest })
}

/// Everything the period views read has been computed.
fn built(conn: &Connection) -> Result<bool> {
    let cat = catalog(conn)?;
    Ok([
        "players",
        "player_games",
        "player_period",
        "metric_catalog",
        "metric_player",
        "player_percentiles",
        "player_champion_metric",
        "metric_reference",
        "metric_values",
    ]
    .iter()
    .all(|t| cat.tables.contains(*t)))
}

pub fn metric_catalog(conn: &Connection) -> Result<Value> {
    let cat = catalog(conn)?;
    if let Some(v) = cat.metrics_json.get() {
        return Ok(v.clone());
    }
    let v = if cat.tables.contains("metric_catalog") {
        let mut out = query_json(
            conn,
            "SELECT metric, label, short, description, unit, category, grain, direction, featured FROM metric_catalog ORDER BY metric",
            &[],
        )?;
        attach_i18n(
            conn,
            &cat,
            "metric_i18n",
            "metric",
            "label, short, description",
            &mut out,
        )?;
        Value::Array(out)
    } else {
        json!([])
    };
    Ok(cat.metrics_json.get_or_init(|| v).clone())
}

/// Adds `i18n: { lang: { <fields> } }` to every row of a catalog (`key`: its name column): the texts in the other
/// languages, which the front end picks from (`label` and co. stay the default language).
fn attach_i18n(
    conn: &Connection,
    cat: &Catalog,
    table: &str,
    key: &str,
    fields: &str,
    rows: &mut [Value],
) -> Result<()> {
    if !cat.tables.contains(table) {
        return Ok(());
    }
    let texts = query_json(
        conn,
        &format!("SELECT {key}, lang, {fields} FROM {table} ORDER BY {key}, lang"),
        &[],
    )?;
    for row in rows.iter_mut() {
        let mut langs = Map::new();
        for t in texts.iter().filter(|t| t[key] == row[key]) {
            let mut fields = Map::new();
            for (k, v) in t.as_object().into_iter().flatten() {
                if k != key && k != "lang" {
                    fields.insert(k.clone(), v.clone());
                }
            }
            if let Some(lang) = t["lang"].as_str() {
                langs.insert(lang.to_string(), Value::Object(fields));
            }
        }
        if !langs.is_empty() {
            row["i18n"] = Value::Object(langs);
        }
    }
    Ok(())
}

/// `GET /api/ratings`: `[ { rating, label, description, weights } ]`, with `weights` =
/// `{ common: {metric: weight}, roles: {ROLE: {metric: weight}} }` (a role's weights are complete).
pub fn rating_catalog(conn: &Connection) -> Result<Value> {
    let cat = catalog(conn)?;
    if let Some(v) = cat.ratings_json.get() {
        return Ok(v.clone());
    }
    if !cat.tables.contains("rating_catalog") {
        return Ok(json!([]));
    }
    let mut out = query_json(
        conn,
        "SELECT rating, label, description FROM rating_catalog ORDER BY rating",
        &[],
    )?;
    attach_i18n(
        conn,
        &cat,
        "rating_i18n",
        "rating",
        "label, description",
        &mut out,
    )?;
    let weights = query_json(
        conn,
        "SELECT rating, role, metric, weight FROM rating_weights ORDER BY rating, role NULLS FIRST, metric",
        &[],
    )?;
    for r in &mut out {
        let mut common = Map::new();
        let mut roles: Map<String, Value> = Map::new();
        for w in weights.iter().filter(|w| w["rating"] == r["rating"]) {
            let Some(metric) = w["metric"].as_str() else {
                continue;
            };
            match w["role"].as_str() {
                None => {
                    common.insert(metric.to_string(), w["weight"].clone());
                }
                Some(role) => {
                    if let Value::Object(m) =
                        roles.entry(role.to_string()).or_insert_with(|| json!({}))
                    {
                        m.insert(metric.to_string(), w["weight"].clone());
                    }
                }
            }
        }
        r["weights"] = json!({ "common": common, "roles": roles });
    }
    Ok(cat.ratings_json.get_or_init(|| Value::Array(out)).clone())
}

/// The rating `champion=` uses when no `sort=rating:<name>` names one: `overall` if there is one, else the first.
fn default_rating(conn: &Connection) -> Result<Option<String>> {
    Ok(catalog(conn)?.ratings.first().cloned())
}

const PAGE_MAX: usize = 500;
/// The most puuids `ids` takes: a watchlist, not a dump of the table.
const IDS_MAX: usize = 1000;

/// `GET /api/players`: one page of the players active in the period, with the percentiles of their
/// main role in that period.
pub fn players_page(conn: &Connection, q: &PlayersQuery) -> Result<Value> {
    if !built(conn)? || !has_table(conn, "player_list")? {
        return Ok(json!({ "total": 0, "players": [] }));
    }
    let per = period(conn, q.period.as_deref())?;
    // `player_list` holds, per period, the players with games in it, their columns, the percentiles and the ratings
    // of their main role: a page is a scan of one table.
    let mut join = String::new();
    let mut wheres = vec![format!("p.period_days = {}", per.days)];
    if let Some(role) = nonempty(&q.role) {
        wheres.push(format!("p.main_role = '{}'", lit(&role.to_uppercase())));
    }
    if let Some(text) = nonempty(&q.q) {
        wheres.push(format!(
            "contains(lower(p.riot_id), lower('{}'))",
            lit(text)
        ));
    }
    if let Some(tiers) = nonempty(&q.tier) {
        wheres.push(tier_filter(tiers)?);
    }
    for (name, v, op) in [("lp_min", &q.lp_min, ">="), ("lp_max", &q.lp_max, "<=")] {
        if let Some(s) = nonempty(v) {
            let n = s
                .parse::<i64>()
                .map_err(|_| BadRequest(format!("{name} must be a number, got {s:?}")))?;
            wheres.push(format!("p.league_points {op} {n}"));
        }
    }
    match nonempty(&q.tracked) {
        None => {}
        Some("true" | "1") => wheres.push("p.tracked".into()),
        Some("false" | "0") => wheres.push("NOT p.tracked".into()),
        Some(other) => {
            return Err(BadRequest(format!("tracked must be true or false, got {other:?}")).into())
        }
    }
    if let Some(ids) = &q.ids {
        let ids: Vec<String> = ids
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("pw_player_id('{}')", lit(s)))
            .collect();
        if ids.len() > IDS_MAX {
            return Err(BadRequest(format!("ids takes at most {IDS_MAX} puuids")).into());
        }
        wheres.push(if ids.is_empty() {
            "false".into()
        } else {
            format!("p.player_id IN ({})", ids.join(", "))
        });
    }
    let dir = match nonempty(&q.dir).map(str::to_lowercase).as_deref() {
        None | Some("desc") => "DESC",
        Some("asc") => "ASC",
        Some(other) => {
            return Err(BadRequest(format!("dir must be asc or desc, got {other:?}")).into())
        }
    };
    let cat = catalog(conn)?;
    let has_ratings = cat.tables.contains("player_rating") && cat.tables.contains("rating_catalog");
    // `player_list.ratings` follows the names of the ratings in alphabetical order.
    let mut rating_names: Vec<&String> = cat.ratings.iter().collect();
    rating_names.sort();
    let mut sort_rating = None;
    let mut sort = match nonempty(&q.sort) {
        None | Some("lp") => "p.league_points".to_string(),
        Some("games") => "p.games".to_string(),
        Some("winrate") => "p.winrate".to_string(),
        Some(sort) if sort.starts_with("rating:") => {
            let name = &sort["rating:".len()..];
            let Some(i) = rating_names
                .iter()
                .position(|r| *r == name)
                .filter(|_| has_ratings)
            else {
                return Err(BadRequest(format!("unknown rating {name:?} in sort")).into());
            };
            sort_rating = Some(name.to_string());
            format!("p.ratings[{}]", i + 1)
        }
        Some(metric) => {
            let Some(i) = cat.metrics.iter().position(|(m, _)| m == metric) else {
                return Err(BadRequest(format!("unknown sort {metric:?}")).into());
            };
            // `tenths` holds every percentile of the main role in tenths of a point (the percentile has one decimal,
            // so nothing is lost) in the order of the catalog, player-grain metrics included.
            format!("p.tenths[{}]", i + 1)
        }
    };
    let parse_n = |name: &str, v: &Option<String>, default: usize| -> Result<usize> {
        match nonempty(v) {
            None => Ok(default),
            Some(s) => s
                .parse::<usize>()
                .map_err(|_| BadRequest(format!("{name} must be a number, got {s:?}")).into()),
        }
    };
    // `champion`: only the players with a rating on it, best first. The rating is the one sorted on
    // (`rating:<name>`), else the default one; a player counts with the role they played it most in
    // (`role` limits that to one role).
    let mut champion_cols = String::new();
    if let Some(champion) = nonempty(&q.champion) {
        let rating = match &sort_rating {
            Some(r) => Some(r.clone()),
            None if has_ratings => default_rating(conn)?,
            None => None,
        };
        let role = nonempty(&q.role)
            .map(|r| format!(" AND role = '{}'", lit(&r.to_uppercase())))
            .unwrap_or_default();
        join.push_str(&format!(
            " JOIN (SELECT player_id, arg_max(score, games) AS champion_rating, max(games) AS champion_games, arg_max(role, games) AS champion_role FROM player_rating
               WHERE rating = '{}' AND period_days = {} AND lower(champion) = lower('{}'){role} GROUP BY player_id) cr ON cr.player_id = p.player_id",
            lit(rating.as_deref().unwrap_or_default()),
            per.days,
            lit(champion)
        ));
        champion_cols = ", cr.champion_rating, cr.champion_games, cr.champion_role".into();
        if nonempty(&q.sort).is_none() || sort_rating.is_some() {
            sort = "cr.champion_rating".into();
        }
    }
    let limit = parse_n("limit", &q.limit, 50)?.min(PAGE_MAX);
    let offset = parse_n("offset", &q.offset, 0)?;
    let from = format!("FROM player_list p {join} WHERE {}", wheres.join(" AND "));
    // The page and the total do not wait for each other. A window counting the rows next to the page carried every
    // matching row to the end of the query: 40 ms at 1,000,000 games, against 2 for the count alone.
    let page_sql = format!(
        "SELECT p.player_id, p.puuid, p.riot_id, p.main_role, p.tier, p.rank, p.league_points, p.games, p.winrate, p.tracked{champion_cols},
             p.tenths AS pc_tenths, p.ratings AS pc_ratings
         {from} ORDER BY {sort} {dir} NULLS LAST, p.riot_id LIMIT {limit} OFFSET {offset}"
    );
    let count_sql = format!("SELECT count(*) {from}");
    let (mut page, total) = alongside(
        conn,
        |conn| query_json(conn, &page_sql, &[]),
        |conn| {
            let t = Instant::now();
            let n: i64 = conn.query_row(&count_sql, [], |r| r.get(0))?;
            span("count", t);
            Ok(n)
        },
    )?;
    let names: Vec<&String> = cat.metrics.iter().map(|(m, _)| m).collect();
    for p in &mut page {
        let Some(o) = p.as_object_mut() else {
            continue;
        };
        // the key of the tables, not of the API: players are named by their puuid
        o.remove("player_id");
        let tenths = o.remove("pc_tenths").unwrap_or(Value::Null);
        let percentiles: Map<String, Value> = tenths
            .as_array()
            .into_iter()
            .flatten()
            .zip(&names)
            .filter_map(|(t, name)| Some(((*name).clone(), json!(t.as_f64()? / 10.0))))
            .collect();
        let scores = o.remove("pc_ratings").unwrap_or(Value::Null);
        let ratings: Map<String, Value> = if has_ratings {
            scores
                .as_array()
                .into_iter()
                .flatten()
                .zip(&rating_names)
                .filter(|(s, _)| !s.is_null())
                .map(|(s, name)| ((*name).clone(), s.clone()))
                .collect()
        } else {
            Map::new()
        };
        o.insert("percentiles".into(), Value::Object(percentiles));
        o.insert("ratings".into(), Value::Object(ratings));
    }
    Ok(json!({ "total": total, "players": page }))
}

/// `tier=MASTER,DIAMOND_I`: the players whose latest rank is one of the tiers, or one of the divisions of a tier
/// (`<TIER>_<DIVISION>`). Names are Riot's, upper-cased; nothing here knows which tiers exist.
fn tier_filter(list: &str) -> Result<String> {
    let word = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphabetic());
    let mut tiers = vec![];
    let mut divisions = vec![];
    for item in list.split(',') {
        let item = item.trim().to_uppercase();
        if item.is_empty() {
            continue;
        }
        match item.split_once('_') {
            None if word(&item) => tiers.push(format!("'{item}'")),
            Some((tier, division)) if word(tier) && word(division) => {
                divisions.push(format!("('{tier}', '{division}')"))
            }
            _ => {
                return Err(BadRequest(format!(
                    "unknown tier {item:?}, expected TIER or TIER_DIVISION"
                ))
                .into())
            }
        }
    }
    if tiers.is_empty() && divisions.is_empty() {
        return Err(BadRequest("tier is empty".into()).into());
    }
    let mut any = vec![];
    if !tiers.is_empty() {
        any.push(format!("p.tier IN ({})", tiers.join(", ")));
    }
    if !divisions.is_empty() {
        any.push(format!("(p.tier, p.rank) IN ({})", divisions.join(", ")));
    }
    Ok(format!("({})", any.join(" OR ")))
}

/// `GET /api/champions`: the champions played in the period (and role), with their number of games, most played
/// first: the choices of the scouting's champion filter.
pub fn champions_played(conn: &Connection, q: &ChampionsQuery) -> Result<Value> {
    if !has_table(conn, "player_games")? {
        return Ok(json!([]));
    }
    let per = period(conn, q.period.as_deref())?;
    let role = nonempty(&q.role).map_or(String::new(), |r| {
        format!(" AND role = '{}'", lit(&r.to_uppercase()))
    });
    Ok(Value::Array(query_json(
        conn,
        &format!(
            "SELECT champion_id, any_value(champion_name) AS champion_name, count(*) AS games
             FROM player_games WHERE {}{role} GROUP BY champion_id ORDER BY games DESC, champion_name",
            per.since("game_start")
        ),
        &[],
    )?))
}

/// Default view of a player (longest period, main role), kept for callers that need no query.
#[cfg(test)]
pub fn player_detail(conn: &Connection, puuid: &str) -> Result<Option<Value>> {
    player_detail_with(conn, puuid, &DetailQuery::default())
}

/// `GET /api/players/{puuid}`: the player, the roles and champions they played in the period, and
/// their metrics for one role (default: the main role of the period), optionally on one champion.
/// With a champion, averages come from that champion's games only; percentiles are still ranked
/// against the role's reference of the period (`metric_reference`). Player-grain metrics cannot be
/// sliced: they are left out then, and come from the longest period otherwise.
pub fn player_detail_with(
    conn: &Connection,
    puuid: &str,
    q: &DetailQuery,
) -> Result<Option<Value>> {
    if !has_table(conn, "players")? {
        return Ok(None);
    }
    if !built(conn)? {
        let Some(Value::Object(mut player)) = query_json(
            conn,
            &format!("SELECT * FROM players WHERE puuid = '{}'", lit(puuid)),
            &[],
        )?
        .into_iter()
        .next() else {
            return Ok(None);
        };
        player.remove("player_id");
        player.insert("roles".into(), json!([]));
        player.insert("champions".into(), json!([]));
        player.insert("metrics".into(), json!([]));
        player.insert("recent_games".into(), json!([]));
        return Ok(Some(Value::Object(player)));
    }
    let per = period(conn, q.period.as_deref())?;
    let (id, db_role): (i64, Option<String>) = conn.query_row(
        "SELECT pw_player_id(?), (SELECT main_role FROM player_period WHERE player_id = pw_player_id(?) AND period_days = ?)",
        params![puuid, puuid, per.days],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let role = match nonempty(&q.role) {
        Some(r) => Some(r.to_uppercase()),
        None => db_role,
    };
    let champion = nonempty(&q.champion);
    // Independent reads on their own connections: the player row, the roles, champions and latest
    // games, the metrics, the ratings and the champion aggregates all run at the same time.
    let cat = catalog(conn)?;
    let has_ratings = has_table(conn, "player_rating")?;
    let (r_player, r_roles, r_champs, r_games, r_metrics, r_ratings, r_heavy) = {
        let puuid_p = puuid.to_string();
        let days_p = per.days;
        let role_champs = role.clone();
        let role_g = role.clone();
        let role_m = role.clone();
        let role_r = role.clone();
        let role_h = role.clone();
        let champ_g = champion.map(str::to_string);
        let champ_m = champion.map(str::to_string);
        let champ_h = champion.map(str::to_string);
        let h_player = worker(cat.clone(), crate::db::reader(conn)?, move |c| {
            Ok(query_json(
                c,
                &format!(
                    // by the key (an integer): the puuid, a long string, was compared on every player (30 ms at
                    // 1,000,000 games); the puuid still has to match
                    "SELECT p.*, pp.games AS pp_games, pp.winrate AS pp_winrate, pp.main_role AS pp_main_role
                     FROM players p LEFT JOIN player_period pp ON pp.player_id = p.player_id AND pp.period_days = {days_p}
                     WHERE p.player_id = {id} AND p.puuid = '{}'",
                    lit(&puuid_p)
                ),
                &[],
            )?
            .into_iter()
            .next())
        });
        let h_roles = worker(cat.clone(), crate::db::reader(conn)?, move |c| {
            player_roles(c, id, per)
        });
        let h_champs = worker(cat.clone(), crate::db::reader(conn)?, move |c| {
            champions_of(c, id, per, role_champs.as_deref())
        });
        let h_games = worker(cat.clone(), crate::db::reader(conn)?, move |c| {
            player_recent(c, id, per, role_g.as_deref(), champ_g.as_deref())
        });
        let h_metrics = worker(cat.clone(), crate::db::reader(conn)?, move |c| {
            match (role_m.as_deref(), champ_m.as_deref()) {
                (Some(role), None) => player_metrics(c, id, role, per),
                _ => Ok(vec![]),
            }
        });
        let h_ratings = worker(cat.clone(), crate::db::reader(conn)?, move |c| {
            match (role_r.as_deref(), has_ratings) {
                (Some(role), true) => player_ratings(c, id, role, per),
                _ => Ok(vec![]),
            }
        });
        let h_heavy = worker(cat, crate::db::reader(conn)?, move |c| {
            match (role_h.as_deref(), champ_h.as_deref()) {
                (Some(role), None) => champion_metrics(c, id, role, per),
                (Some(role), Some(champion)) => champion_sliced_metrics(c, id, role, champion, per),
                _ => Ok(vec![]),
            }
        });
        (
            join_worker(h_player),
            join_worker(h_roles),
            join_worker(h_champs),
            join_worker(h_games),
            join_worker(h_metrics),
            join_worker(h_ratings),
            join_worker(h_heavy),
        )
    };
    let (player_row, spans) = r_player?;
    SPANS.with(|s| s.borrow_mut().extend(spans));
    let (roles, spans) = r_roles?;
    SPANS.with(|s| s.borrow_mut().extend(spans));
    let (champion_list, spans) = r_champs?;
    SPANS.with(|s| s.borrow_mut().extend(spans));
    let (games, spans) = r_games?;
    SPANS.with(|s| s.borrow_mut().extend(spans));
    let (mut metrics, spans) = r_metrics?;
    SPANS.with(|s| s.borrow_mut().extend(spans));
    let (ratings, spans) = r_ratings?;
    SPANS.with(|s| s.borrow_mut().extend(spans));
    let (heavy, spans) = r_heavy?;
    SPANS.with(|s| s.borrow_mut().extend(spans));
    let Some(Value::Object(mut player)) = player_row else {
        return Ok(None);
    };
    // The puuid is translated once: every table below is keyed by player_id.
    player.remove("player_id");
    let pp_games = player.remove("pp_games").unwrap_or(Value::Null);
    let pp_winrate = player.remove("pp_winrate").unwrap_or(Value::Null);
    let pp_main_role = player.remove("pp_main_role").unwrap_or(Value::Null);
    if pp_games.is_null() {
        player.insert("games".into(), json!(0));
        player.insert("winrate".into(), Value::Null);
        player.insert("main_role".into(), Value::Null);
    } else {
        player.insert("games".into(), pp_games);
        player.insert("winrate".into(), pp_winrate);
        player.insert("main_role".into(), pp_main_role);
    }
    let mut champion_metrics = vec![];
    if champion.is_some() {
        metrics = heavy;
    } else {
        champion_metrics = heavy;
    }
    player.insert("ratings".into(), Value::Array(ratings));
    player.insert("champion_metrics".into(), Value::Array(champion_metrics));
    player.insert("period_days".into(), json!(per.days));
    player.insert("role".into(), json!(role));
    player.insert("champion".into(), json!(champion));
    player.insert("roles".into(), Value::Array(roles));
    player.insert("champions".into(), champion_list);
    player.insert("metrics".into(), Value::Array(metrics));
    player.insert("recent_games".into(), Value::Array(games));
    Ok(Some(Value::Object(player)))
}

type QueryJob<T> = std::thread::JoinHandle<Result<(T, Vec<(String, f64)>)>>;

/// A `metric IN (...)` condition for the metrics in `list`, or `false` when it is empty.
fn metric_list_in(column: &str, list: &[String]) -> String {
    if list.is_empty() {
        "false".to_string()
    } else {
        format!(
            "{column} IN ({})",
            list.iter()
                .map(|m| format!("'{}'", lit(m)))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

/// A job running on its own reader connection, with the schema and its SQL timings kept per thread.
fn worker<T: Send + 'static>(
    cat: Arc<Catalog>,
    conn: Connection,
    f: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
) -> QueryJob<T> {
    std::thread::spawn(move || {
        CATALOG.with(|k| *k.borrow_mut() = Some(cat));
        SPANS.with(|s| s.borrow_mut().clear());
        let out = f(&conn);
        let spans = SPANS.with(|s| std::mem::take(&mut *s.borrow_mut()));
        Ok((out?, spans))
    })
}

fn join_worker<T>(h: QueryJob<T>) -> Result<(T, Vec<(String, f64)>)> {
    h.join()
        .map_err(|_| anyhow::anyhow!("a query thread panicked"))?
}

/// The player's metrics for the sheet's role and the period (player-grain metrics: the longest period).
fn player_metrics(conn: &Connection, id: i64, role: &str, per: Period) -> Result<Vec<Value>> {
    let cat = catalog(conn)?;
    let names = cat
        .metrics
        .iter()
        .map(|(m, _)| format!("'{}'", lit(m)))
        .collect::<Vec<_>>()
        .join(", ");
    let player_metrics = cat
        .metrics
        .iter()
        .filter(|(_, player_grain)| *player_grain)
        .map(|(m, _)| format!("'{}'", lit(m)))
        .collect::<Vec<_>>()
        .join(", ");
    let period = if per.days == per.longest || player_metrics.is_empty() {
        format!("mp.period_days = {}", per.days)
    } else {
        format!(
            "((mp.period_days = {} AND mp.metric NOT IN ({player_metrics})) OR (mp.period_days = {} AND mp.metric IN ({player_metrics})))",
            per.days, per.longest
        )
    };
    query_json(
        conn,
        &format!(
            // The percentiles move with every lot for everybody: they are stored packed in
            // `player_percentiles` (tenths, in the order of the catalog), not in `metric_player`.
            "SELECT mp.metric, mp.role, mp.period_days, mp.games, mp.avg_value, mp.stddev,
                 pc.tenths[list_position([{names}], mp.metric)] / 10 AS percentile, coalesce(r.total, 0) AS reference_players
             FROM metric_player mp
             LEFT JOIN player_percentiles pc ON pc.player_id = mp.player_id AND pc.role = mp.role AND pc.period_days = {days}
             LEFT JOIN metric_reference r ON r.metric = mp.metric AND r.role = mp.role AND r.period_days = mp.period_days
                 AND r.score = '-infinity'::DOUBLE
             WHERE mp.player_id = {id} AND mp.role = '{role}' AND {period}
             ORDER BY mp.metric",
            role = lit(role),
            days = per.days
        ),
        &[],
    )
}

/// Every rating of the role in the period: all champions (champion null) first, then each champion.
fn player_ratings(conn: &Connection, id: i64, role: &str, per: Period) -> Result<Vec<Value>> {
    query_json(
        conn,
        &format!(
            "SELECT rating, champion, games, score, coverage FROM player_rating
             WHERE player_id = {id} AND role = '{}' AND period_days = {} ORDER BY rating, champion NULLS FIRST",
            lit(role),
            per.days
        ),
        &[],
    )
}

/// The player's games per role in the period, most played first.
fn player_roles(conn: &Connection, id: i64, per: Period) -> Result<Vec<Value>> {
    query_json(
        conn,
        &format!(
            "SELECT role, count(*) AS games FROM player_games WHERE player_id = {id} AND role IS NOT NULL AND {} GROUP BY role ORDER BY games DESC, role",
            per.since("game_start")
        ),
        &[],
    )
}

/// The latest games of the period, restricted to the sheet's role and champion when given.
fn player_recent(
    conn: &Connection,
    id: i64,
    per: Period,
    role: Option<&str>,
    champion: Option<&str>,
) -> Result<Vec<Value>> {
    let mut recent = vec![format!("g.player_id = {id}"), per.since("g.game_start")];
    if let Some(r) = role {
        recent.push(format!("g.role = '{}'", lit(r)));
    }
    if let Some(c) = champion {
        recent.push(format!("lower(g.champion_name) = lower('{}')", lit(c)));
    }
    let (lp_join, lp_col) = if has_table(conn, "prof_lp_games")? {
        (
            "LEFT JOIN prof_lp_games l ON l.player_id = g.player_id AND l.match_key = g.match_key",
            "l.lp_delta",
        )
    } else {
        ("", "NULL")
    };
    query_json(
        conn,
        &format!(
            "SELECT g.match_id, g.game_start, g.champion_name, g.champion_id, g.role, g.kills, g.deaths,
                 g.assists, g.win, {lp_col} AS lp_delta
             FROM player_games g {lp_join} WHERE {} ORDER BY g.game_start DESC LIMIT 20",
            recent.join(" AND ")
        ),
        &[],
    )
}

/// A champion's own averages on the role's metrics, ranked in the role's reference of the period.
fn champion_sliced_metrics(
    conn: &Connection,
    id: i64,
    role: &str,
    champion: &str,
    per: Period,
) -> Result<Vec<Value>> {
    let champion = lit(champion);
    let role = lit(role);
    query_json(
        conn,
        &format!(
            "WITH mv AS MATERIALIZED (
                 SELECT match_key, metric, value FROM metric_values
                 WHERE player_id = {id} AND role = '{role}'
             ),
             g AS (
                 SELECT match_key FROM player_games
                 WHERE player_id = {id} AND role = '{role}' AND lower(champion_name) = lower('{champion}') AND {since}
             ),
             a AS (
                 SELECT mv.metric, count(*) AS games, avg(mv.value) AS avg_value, coalesce(stddev_pop(mv.value), 0) AS stddev,
                     {score} AS score
                 FROM mv JOIN g USING (match_key) JOIN metric_catalog c USING (metric)
                 GROUP BY mv.metric, c.direction
             )
             SELECT a.metric, '{role}' AS role, {days} AS period_days, a.games, a.avg_value, a.stddev,
                 {PERCENTILE_SQL} AS percentile, coalesce(r.total, 0) AS reference_players
             FROM a ASOF LEFT JOIN (
                 SELECT metric, score, below, equal, total FROM metric_reference
                 WHERE role = '{role}' AND period_days = {days}
             ) r
                 ON a.metric = r.metric AND a.score >= r.score
             ORDER BY a.metric",
            since = per.since("game_start"),
            days = per.days,
            score = crate::metrics::score_sql("c.direction", "avg(mv.value)")
        ),
        &[],
    )
}

/// Runs `heavy` on a clone of the connection while `light` runs on this one, and returns both once they are done.
fn alongside<L, H: Send>(
    conn: &Connection,
    light: impl FnOnce(&Connection) -> Result<L>,
    heavy: impl FnOnce(&Connection) -> Result<H> + Send,
) -> Result<(L, H)> {
    let cat = catalog(conn)?;
    let other = crate::db::reader(conn)?;
    std::thread::scope(|s| {
        let h = s.spawn(move || {
            CATALOG.with(|k| *k.borrow_mut() = Some(cat));
            SPANS.with(|s| s.borrow_mut().clear());
            let out = heavy(&other);
            (out, SPANS.with(|s| std::mem::take(&mut *s.borrow_mut())))
        });
        let l = light(conn);
        let (out, spans) = h
            .join()
            .map_err(|_| anyhow::anyhow!("a query thread panicked"))?;
        SPANS.with(|s| s.borrow_mut().extend(spans));
        Ok((l?, out?))
    })
}

/// The `featured` metrics of every champion the player played in the role and period at least
/// `rating_min_games` times: `[ { champion, games, metrics: { metric: percentile } } ]`, most played
/// first. Averages on the champion's games are ranked in the role's reference with one `ASOF JOIN`,
/// like the champion filter and the champion ratings do.
fn champion_metrics(conn: &Connection, id: i64, role: &str, per: Period) -> Result<Vec<Value>> {
    if !has_table(conn, "player_champion_metric")? || !has_table(conn, "metric_reference")? {
        return Ok(vec![]);
    }
    let cat = catalog(conn)?;
    // Ranked by the ratings stage: a lookup.
    let rows = if cat.tables.contains("player_champion_percentiles") {
        query_json(
            conn,
            &format!(
                "SELECT champion, games, metric, percentile FROM player_champion_percentiles
                 WHERE player_id = {id} AND role = '{}' AND period_days = {} AND games >= {}
                 ORDER BY games DESC, champion, metric",
                lit(role),
                per.days,
                cat.rating_min_games
            ),
            &[],
        )?
    } else {
        champion_metrics_ranked(conn, id, role, per)?
    };
    let mut out: Vec<Value> = vec![];
    for r in rows {
        if out.last().is_none_or(|l| l["champion"] != r["champion"]) {
            out.push(json!({ "champion": r["champion"], "games": r["games"], "metrics": {} }));
        }
        if let (Some(metric), false) = (r["metric"].as_str(), r["percentile"].is_null()) {
            out.last_mut().unwrap()["metrics"][metric] = r["percentile"].clone();
        }
    }
    Ok(out)
}

/// `champion_metrics` without the ratings stage: the averages ranked here.
fn champion_metrics_ranked(
    conn: &Connection,
    id: i64,
    role: &str,
    per: Period,
) -> Result<Vec<Value>> {
    let cat = catalog(conn)?;
    let min_games = cat.rating_min_games;
    let featured = metric_list_in("metric", &cat.featured);
    let role = role.to_string();
    query_json(
        conn,
        &format!(
            "WITH a AS (
                 SELECT p.champion, p.games, p.metric,
                     {score} AS score
                 FROM player_champion_metric p JOIN metric_catalog c USING (metric)
                 WHERE p.player_id = {id} AND p.role = '{role}' AND p.period_days = {days}
                   AND p.games >= {min_games} AND {featured_p}
             )
             SELECT a.champion, a.games, a.metric, {PERCENTILE_SQL} AS percentile
             FROM a ASOF LEFT JOIN (
                 SELECT metric, score, below, equal, total FROM metric_reference
                 WHERE role = '{role}' AND period_days = {days} AND {featured}
             ) r
                 ON a.metric = r.metric AND a.score >= r.score
             ORDER BY a.games DESC, a.champion, a.metric",
            days = per.days,
            featured_p = metric_list_in("p.metric", &cat.featured),
            score = crate::metrics::score_sql("c.direction", "p.avg_value")
        ),
        &[],
    )
}

/// The key of a player in the tables (`players.player_id`), from the puuid the API names them by.
fn player_id(conn: &Connection, puuid: &str) -> Result<i64> {
    Ok(conn.query_row("SELECT pw_player_id(?)", [puuid], |r| r.get(0))?)
}

/// Games, win rate and average KDA per champion played by the player in the period (and role).
pub fn champions(conn: &Connection, puuid: &str, per: Period, role: Option<&str>) -> Result<Value> {
    champions_of(conn, player_id(conn, puuid)?, per, role)
}

fn champions_of(conn: &Connection, id: i64, per: Period, role: Option<&str>) -> Result<Value> {
    if !has_table(conn, "player_games")? {
        return Ok(json!([]));
    }
    let role = role.map_or(String::new(), |r| format!(" AND role = '{}'", lit(r)));
    Ok(Value::Array(query_json(
        conn,
        &format!(
            "SELECT champion_id, any_value(champion_name) AS champion_name, count(*) AS games,
                 avg(win::INTEGER) AS winrate, avg(kills) AS kills, avg(deaths) AS deaths, avg(assists) AS assists,
                 (sum(kills) + sum(assists)) / greatest(sum(deaths), 1) AS kda
             FROM player_games WHERE player_id = {id} AND {}{role}
             GROUP BY champion_id ORDER BY games DESC, champion_name",
            per.since("game_start")
        ),
        &[],
    )?))
}

/// Teammates met at least 3 times in the period, with the win rate when together.
pub fn duos(conn: &Connection, puuid: &str, per: Period) -> Result<Value> {
    if !has_table(conn, "player_games")? {
        return Ok(json!([]));
    }
    let id = player_id(conn, puuid)?;
    Ok(Value::Array(query_json(
        conn,
        &format!(
            "WITH mine AS (
                 SELECT match_key, team_id, win FROM player_games WHERE player_id = {id} AND {}
             )
             SELECT any_value(b.puuid) AS puuid, arg_max(b.riot_id, b.game_start) AS riot_id, count(*) AS games, avg(a.win::INTEGER) AS winrate
             FROM mine a
             JOIN player_games b ON b.match_key = a.match_key AND b.team_id = a.team_id AND b.player_id <> {id}
             GROUP BY b.player_id HAVING count(*) >= 3
             ORDER BY games DESC, riot_id",
            per.since("game_start"),
        ),
        &[],
    )?))
}

/// The states of the ranked solo entry still seen in the period (the first one may start before it), oldest first.
pub fn rank_history(conn: &Connection, puuid: &str, per: Period) -> Result<Value> {
    if !has_table(conn, "prof_rank_history")? {
        return Ok(json!([]));
    }
    Ok(Value::Array(query_json(
        conn,
        &format!(
            "SELECT collected_at, seen_until, queue_type, tier, rank, league_points, ladder, wins, losses
             FROM prof_rank_history WHERE player_id = {} AND {} ORDER BY collected_at",
            player_id(conn, puuid)?,
            per.since("seen_until")
        ),
        &[],
    )?))
}

/// Every player with the metrics of their main role, longest period (legacy shape, for the engine test).
#[cfg(test)]
pub fn list_players(conn: &Connection) -> Result<Value> {
    if !has_table(conn, "players")? {
        return Ok(json!([]));
    }
    let metrics = if has_table(conn, "metric_player")? {
        "(SELECT json_group_object(mp.metric, json_object('avg', mp.avg_value, 'stddev', mp.stddev,
              'percentile', (SELECT pc.tenths[list_position((SELECT list(metric ORDER BY metric) FROM metric_catalog), mp.metric)] / 10
                             FROM player_percentiles pc WHERE pc.player_id = mp.player_id AND pc.role = mp.role AND pc.period_days = mp.period_days),
              'games', mp.games))
          FROM metric_player mp WHERE mp.player_id = p.player_id AND mp.role IS NOT DISTINCT FROM p.main_role
            AND mp.period_days = (SELECT max(period_days) FROM metric_periods))"
    } else {
        "NULL"
    };
    Ok(Value::Array(query_json(
        conn,
        &format!("SELECT p.*, coalesce({metrics}, '{{}}'::JSON) AS metrics FROM players p ORDER BY p.games DESC, p.riot_id"),
        &[],
    )?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::fixture;

    fn page(db: &Db, query: &str) -> Value {
        let q: PlayersQuery = serde_urlencoded_like(query);
        db.with(|c| players_page(c, &q)).unwrap()
    }

    /// Minimal `a=b&c=d` parser (no escapes): the fixture queries are plain.
    fn serde_urlencoded_like(query: &str) -> PlayersQuery {
        let mut q = PlayersQuery::default();
        for kv in query.split('&').filter(|s| !s.is_empty()) {
            let (k, v) = kv.split_once('=').unwrap();
            let v = Some(v.to_string());
            match k {
                "period" => q.period = v,
                "role" => q.role = v,
                "q" => q.q = v,
                "tracked" => q.tracked = v,
                "sort" => q.sort = v,
                "dir" => q.dir = v,
                "limit" => q.limit = v,
                "offset" => q.offset = v,
                "champion" => q.champion = v,
                "tier" => q.tier = v,
                "lp_min" => q.lp_min = v,
                "lp_max" => q.lp_max = v,
                "ids" => q.ids = v,
                _ => panic!("{k}"),
            }
        }
        q
    }

    fn names(v: &Value) -> Vec<&str> {
        v["players"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["puuid"].as_str().unwrap())
            .collect()
    }

    #[test]
    fn players_by_period_filter_sort_and_page() {
        let db = fixture::db();
        // default: longest period, by league points
        let all = page(&db, "");
        assert_eq!(all["total"], 3);
        assert_eq!(names(&all), ["b", "a", "c"]);
        assert_eq!(all["players"][1]["percentiles"]["m"], 50.0);
        assert_eq!(all["players"][1]["games"], 3);
        assert_eq!(all["players"][1]["tracked"], true);
        assert_eq!(all["players"][0]["tracked"], false);
        // c played only 15+ days ago: absent from 7 days, and the percentiles are those of the period
        let week = page(&db, "period=7");
        assert_eq!(week["total"], 2);
        assert_eq!(names(&week), ["b", "a"]);
        assert_eq!(week["players"][1]["percentiles"]["m"], 75.0);
        assert_eq!(week["players"][0]["games"], 2);
        // player-grain percentiles come from the longest period
        assert_eq!(week["players"][0]["percentiles"]["p"], 75.0);
        // sorts, direction
        assert_eq!(names(&page(&db, "sort=m")), ["b", "a", "c"]);
        assert_eq!(names(&page(&db, "sort=m&dir=asc")), ["c", "a", "b"]);
        assert_eq!(names(&page(&db, "sort=games&dir=asc&period=7")), ["b", "a"]);
        assert_eq!(names(&page(&db, "sort=winrate")).len(), 3);
        assert_eq!(names(&page(&db, "sort=p&period=7")), ["b", "a"]);
        // filters
        assert_eq!(names(&page(&db, "tracked=true")), ["a"]);
        assert_eq!(names(&page(&db, "tracked=false")), ["b", "c"]);
        assert_eq!(names(&page(&db, "ids=c,a,unknown")), ["a", "c"]);
        assert_eq!(names(&page(&db, "ids=c&period=7")).len(), 0);
        assert_eq!(
            page(&db, "ids=")["total"],
            0,
            "an empty watchlist is no player"
        );
        assert_eq!(
            names(&page(&db, "q=B%23")).len(),
            0,
            "no url decoding here: literal text"
        );
        assert_eq!(names(&page(&db, "q=c")), ["c"]);
        assert_eq!(names(&page(&db, "role=jungle")).len(), 3);
        assert_eq!(page(&db, "role=TOP")["total"], 0);
        // pagination: total ignores the page
        let p = page(&db, "limit=1&offset=1");
        assert_eq!((p["total"].as_i64(), names(&p)), (Some(3), vec!["a"]));
        assert_eq!(names(&page(&db, "limit=2&offset=2")), ["c"]);
        assert_eq!(
            page(&db, "offset=9")["players"].as_array().unwrap().len(),
            0
        );
        // errors are the client's
        let bad = |q: &str| {
            let q = serde_urlencoded_like(q);
            db.with(|c| players_page(c, &q))
                .unwrap_err()
                .downcast_ref::<BadRequest>()
                .is_some()
        };
        assert!(
            bad("period=5")
                && bad("sort=nothing")
                && bad("dir=up")
                && bad("limit=x")
                && bad("tracked=maybe")
                && bad("tier=MASTER'")
                && bad("tier=DIAMOND_")
                && bad("tier=,")
                && bad("lp_min=lots")
        );
    }

    #[test]
    fn players_by_rank_and_league_points() {
        let db = fixture::db();
        // a: MASTER I 500, b: CHALLENGER I 800, c: MASTER I 100
        assert_eq!(names(&page(&db, "tier=master")), ["a", "c"]);
        assert_eq!(names(&page(&db, "tier=CHALLENGER,MASTER")), ["b", "a", "c"]);
        assert_eq!(names(&page(&db, "tier=MASTER_I")), ["a", "c"]);
        assert_eq!(page(&db, "tier=MASTER_II")["total"], 0);
        assert_eq!(
            names(&page(&db, "tier=CHALLENGER,MASTER_I")),
            ["b", "a", "c"]
        );
        assert_eq!(names(&page(&db, "lp_min=500")), ["b", "a"]);
        assert_eq!(names(&page(&db, "lp_max=500")), ["a", "c"]);
        assert_eq!(names(&page(&db, "lp_min=200&lp_max=600")), ["a"]);
        assert_eq!(names(&page(&db, "tier=MASTER&lp_min=200")), ["a"]);
        // with the other filters and a sort
        assert_eq!(names(&page(&db, "tier=MASTER&sort=m&dir=asc")), ["c", "a"]);
        assert_eq!(names(&page(&db, "tier=MASTER&period=7")), ["a"]);
    }

    #[test]
    fn champions_played_by_period_and_role() {
        let db = fixture::db();
        let list = |period: &str, role: &str| {
            let opt = |s: &str| (!s.is_empty()).then(|| s.to_string());
            let q = ChampionsQuery {
                period: opt(period),
                role: opt(role),
            };
            db.with(|c| champions_played(c, &q)).unwrap()
        };
        assert_eq!(
            list("", ""),
            json!([
                { "champion_id": 1, "champion_name": "Nidalee", "games": 6 },
                { "champion_id": 2, "champion_name": "Lee Sin", "games": 2 }
            ])
        );
        // the 7 days leave out the games of 20 and 21 days ago
        assert_eq!(list("7", "")[0]["games"], 4);
        assert_eq!(list("7", "")[1]["games"], 1);
        assert_eq!(list("", "jungle").as_array().unwrap().len(), 2);
        assert_eq!(list("", "TOP"), json!([]));
    }

    fn detail(db: &Db, period: &str, role: &str, champion: &str) -> Value {
        let opt = |s: &str| (!s.is_empty()).then(|| s.to_string());
        let q = DetailQuery {
            period: opt(period),
            role: opt(role),
            champion: opt(champion),
        };
        db.with(|c| player_detail_with(c, "a", &q))
            .unwrap()
            .unwrap()
    }

    fn metric<'a>(d: &'a Value, name: &str) -> &'a Value {
        d["metrics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["metric"] == name)
            .unwrap()
    }

    #[test]
    fn detail_by_period_and_champion() {
        let db = fixture::db();
        let d = detail(&db, "", "", "");
        assert_eq!(d["role"], "JUNGLE");
        assert_eq!(d["roles"][0]["games"], 3);
        assert_eq!(d["champions"][0]["champion_name"], "Nidalee");
        assert_eq!(d["champions"][0]["games"], 2);
        assert_eq!(d["recent_games"].as_array().unwrap().len(), 3);
        assert_eq!(metric(&d, "m")["percentile"], 50.0);
        assert_eq!(metric(&d, "m")["reference_players"], 3);
        // same player, the 7 days: the reference shrinks to the players active in them
        let w = detail(&db, "7", "", "");
        assert_eq!(metric(&w, "m")["percentile"], 75.0);
        assert_eq!(metric(&w, "m")["reference_players"], 2);
        assert_eq!(
            metric(&w, "p")["period_days"],
            30,
            "player-grain metrics come from the longest period"
        );
        // champion filter: Nidalee only (values 10 and 20), ranked in the role's reference (6, 23.3, 34.7)
        let n = detail(&db, "", "JUNGLE", "nidalee");
        let m = metric(&n, "m");
        assert_eq!(
            (
                m["games"].as_i64(),
                m["avg_value"].as_f64(),
                m["stddev"].as_f64()
            ),
            (Some(2), Some(15.0), Some(5.0))
        );
        assert_eq!(m["percentile"], 33.3);
        assert_eq!(m["reference_players"], 3);
        assert_eq!(metric(&n, "l")["percentile"], 66.7);
        assert!(
            n["metrics"]
                .as_array()
                .unwrap()
                .iter()
                .all(|m| m["metric"] != "p"),
            "no per-game value to slice"
        );
        assert_eq!(n["recent_games"].as_array().unwrap().len(), 2);
        // a champion played once, above every reference score
        let l = detail(&db, "", "JUNGLE", "Lee Sin");
        assert_eq!(metric(&l, "m")["avg_value"], 40.0);
        assert_eq!(metric(&l, "m")["percentile"], 100.0);
        // a champion never played
        assert_eq!(detail(&db, "", "JUNGLE", "Zed")["metrics"], json!([]));
        // a role never played
        assert_eq!(detail(&db, "", "TOP", "")["metrics"], json!([]));
        // 7 days, champion filter, reference of the 7 days (2 players)
        let wn = detail(&db, "7", "JUNGLE", "Nidalee");
        assert_eq!(metric(&wn, "m")["reference_players"], 2);
        assert_eq!(metric(&wn, "m")["percentile"], 50.0);
        assert!(db
            .with(|c| player_detail_with(c, "nobody", &DetailQuery::default()))
            .unwrap()
            .is_none());
    }

    #[test]
    fn ratings_in_the_catalog_the_list_and_the_detail() {
        use crate::ratings::fixture::{db, rating};
        let db = db(&[
            rating(
                "r",
                "label = \"R\"\n[weights]\nm = 1\n[weights.JUNGLE]\nl = 2",
            ),
            rating("s", "[weights]\nm = 1"),
        ]);
        // metrics carry their abbreviated label (the label when the file has none)
        let metrics = db.with(metric_catalog).unwrap();
        assert_eq!(metrics[0]["short"], metrics[0]["label"]);
        let cat = db.with(rating_catalog).unwrap();
        assert_eq!(cat.as_array().unwrap().len(), 2);
        assert_eq!(cat[0]["label"], "R");
        assert_eq!(cat[0]["weights"]["common"], json!({ "m": 1.0 }));
        assert_eq!(
            cat[0]["weights"]["roles"],
            json!({ "JUNGLE": { "l": 2.0, "m": 1.0 } })
        );
        assert_eq!(cat[1]["weights"]["roles"], json!({}));
        // sorted by a rating: s is m alone, shrunk: b 62.5, a 50, c 40.5
        let by = page(&db, "sort=rating:s");
        assert_eq!(names(&by), ["b", "a", "c"]);
        assert_eq!(by["players"][0]["ratings"]["s"], 62.5);
        assert_eq!(by["players"][1]["ratings"]["s"], 50.0);
        assert_eq!(names(&page(&db, "sort=rating:s&dir=asc")), ["c", "a", "b"]);
        // r on jungle is l alone: the order flips
        assert_eq!(names(&page(&db, "sort=rating:r")), ["c", "a", "b"]);
        assert_eq!(
            page(&db, "")["players"][0]["ratings"]
                .as_object()
                .unwrap()
                .len(),
            2
        );
        // 7 days: only a and b
        assert_eq!(names(&page(&db, "sort=rating:s&period=7")).len(), 2);
        // champion filter: players rated on Nidalee (2+ games), best first, with the rating and games
        let n = page(&db, "champion=nidalee&sort=rating:s");
        assert_eq!(names(&n), ["a", "c", "b"]);
        assert_eq!(n["total"], 3);
        assert_eq!(n["players"][0]["champion_games"], 2);
        assert_eq!(n["players"][0]["champion_role"], "JUNGLE");
        assert_eq!(n["players"][0]["champion_rating"], 45.2);
        assert_eq!(
            n["players"][0]["ratings"]["s"], 50.0,
            "the role rating is still given"
        );
        // without a sort it ranks by the default (first: r, which weighs l, lower-is-better) rating
        assert_eq!(names(&page(&db, "champion=Nidalee")), ["b", "c", "a"]);
        assert_eq!(
            names(&page(&db, "champion=Nidalee&dir=asc")),
            ["a", "c", "b"]
        );
        // a champion nobody has enough games on, and a role nobody has
        assert_eq!(page(&db, "champion=Lee Sin")["total"], 0);
        assert_eq!(page(&db, "champion=Nidalee&role=TOP")["total"], 0);
        assert_eq!(
            names(&page(&db, "champion=Nidalee&role=JUNGLE&tracked=true")),
            ["a"]
        );
        // unknown rating
        let q = serde_urlencoded_like("sort=rating:zzz");
        assert!(db
            .with(|c| players_page(c, &q))
            .unwrap_err()
            .downcast_ref::<BadRequest>()
            .is_some());
        // detail: the rating of every champion of the role, all champions first
        let d = detail(&db, "", "", "");
        let r: Vec<_> = d["ratings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (r["rating"].as_str().unwrap(), r["champion"].as_str()))
            .collect();
        assert_eq!(
            r,
            [
                ("r", None),
                ("r", Some("Nidalee")),
                ("s", None),
                ("s", Some("Nidalee"))
            ]
        );
        assert_eq!(d["ratings"][2]["games"], 3);
        assert_eq!(d["ratings"][2]["score"], 50.0);
        assert_eq!(d["ratings"][2]["coverage"], 1.0);
        assert_eq!(detail(&db, "", "TOP", "")["ratings"], json!([]));
        // the champions of the sheet with their featured percentiles (rating_min_games = 2: Nidalee only)
        let cm = d["champion_metrics"].as_array().unwrap();
        assert_eq!(cm.len(), 1);
        assert_eq!(
            (cm[0]["champion"].as_str(), cm[0]["games"].as_i64()),
            (Some("Nidalee"), Some(2))
        );
        assert_eq!(cm[0]["metrics"], json!({ "m": 33.3 }));
        assert_eq!(
            detail(&db, "", "JUNGLE", "Nidalee")["champion_metrics"],
            json!([])
        );
        assert_eq!(detail(&db, "", "TOP", "")["champion_metrics"], json!([]));
    }

    #[test]
    fn recent_games_follow_the_role_of_the_sheet() {
        let db = fixture::db();
        db.with(|c| {
            c.execute_batch(
                "INSERT INTO player_games SELECT player_id, pw_match_key('EUW1_9'), puuid, 'EUW1_9', team_id, game_start, champion_id, champion_name, 'TOP', win, kills, deaths, assists, riot_id FROM player_games WHERE puuid = 'a' AND match_id = 'EUW1_1'",
            )?;
            Ok(())
        })
        .unwrap();
        // main role (JUNGLE, 3 games): the TOP game is not on the sheet
        let d = detail(&db, "", "", "");
        assert_eq!(d["role"], "JUNGLE");
        let games = d["recent_games"].as_array().unwrap();
        assert_eq!(games.len(), 3);
        assert!(games.iter().all(|g| g["role"] == "JUNGLE"));
        let t = detail(&db, "", "top", "");
        assert_eq!(t["recent_games"].as_array().unwrap().len(), 1);
        assert_eq!(t["recent_games"][0]["role"], "TOP");
    }

    #[test]
    fn champions_duos_and_rank_history() {
        let db = fixture::db();
        let per = db.with(|c| period(c, None)).unwrap();
        assert_eq!(
            per,
            Period {
                days: 30,
                longest: 30
            }
        );
        let ch = db.with(|c| champions(c, "a", per, None)).unwrap();
        assert_eq!(ch[0]["champion_name"], "Nidalee");
        assert_eq!(ch[0]["games"], 2);
        assert_eq!(ch[0]["winrate"], 1.0);
        assert_eq!(ch[0]["kda"], 5.0);
        // every fixture player is on team 100: a met b twice in 3 days, c never in the same game
        let d = db.with(|c| duos(c, "a", per)).unwrap();
        assert_eq!(d.as_array().unwrap().len(), 0, "needs 3 games together");
        db.with(|c| {
            c.execute_batch(
                "INSERT INTO stg_participants SELECT pw_match_key('EUW1_9'), player_id, 'EUW1_9', puuid, team_id, game_start, champion_id, champion_name, role, win, kills, deaths, assists, riot_id FROM stg_participants WHERE match_id = 'EUW1_1';
                 INSERT INTO stg_participants SELECT pw_match_key('EUW1_8'), player_id, 'EUW1_8', puuid, team_id, game_start, champion_id, champion_name, role, win, kills, deaths, assists, riot_id FROM stg_participants WHERE match_id = 'EUW1_1';
                 CREATE OR REPLACE TABLE player_games AS SELECT * FROM stg_participants;
                 CREATE TABLE prof_rank_history AS SELECT pw_player_id(puuid) AS player_id, * FROM (VALUES
                     ('a', make_timestamp(epoch_us(get_current_timestamp())) - INTERVAL '2 days', make_timestamp(epoch_us(get_current_timestamp())) - INTERVAL '1 day', 'RANKED_SOLO_5x5', 'MASTER', 'I', 900, 3700, 10, 5),
                     ('a', make_timestamp(epoch_us(get_current_timestamp())) - INTERVAL '20 days', make_timestamp(epoch_us(get_current_timestamp())) - INTERVAL '10 days', 'RANKED_SOLO_5x5', 'MASTER', 'I', 700, 3500, 8, 5),
                     ('a', make_timestamp(epoch_us(get_current_timestamp())) - INTERVAL '25 days', make_timestamp(epoch_us(get_current_timestamp())) - INTERVAL '6 days', 'RANKED_SOLO_5x5', 'DIAMOND', 'I', 75, 2775, 7, 5)
                 ) t(puuid, collected_at, seen_until, queue_type, tier, rank, league_points, ladder, wins, losses);",
            )?;
            Ok(())
        })
        .unwrap();
        let d = db.with(|c| duos(c, "a", per)).unwrap();
        assert_eq!(
            (d[0]["puuid"].clone(), d[0]["games"].clone()),
            (json!("b"), json!(4))
        );
        let week = Period {
            days: 7,
            longest: 30,
        };
        // a state still seen in the period is in it, even when it started before
        let w = db.with(|c| rank_history(c, "a", week)).unwrap();
        assert_eq!(
            w.as_array()
                .unwrap()
                .iter()
                .map(|r| r["ladder"].clone())
                .collect::<Vec<_>>(),
            [json!(2775), json!(3700)]
        );
        assert_eq!(
            db.with(|c| rank_history(c, "a", per)).unwrap()[0]["tier"],
            "DIAMOND"
        );
        assert_eq!(w[0]["queue_type"], "RANKED_SOLO_5x5");
        assert_eq!(
            db.with(|c| champions(c, "a", week, Some("TOP"))).unwrap(),
            json!([])
        );
    }
    #[test]
    fn readers_are_not_held_up_by_the_writer() {
        let db = fixture::db();
        let readers = Readers::new(&db, 2).unwrap();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let writer = {
            let db = db.clone();
            std::thread::spawn(move || {
                db.with(|c| {
                    c.execute_batch("CREATE OR REPLACE TABLE late AS SELECT 1 AS x")?;
                    started_tx.send(()).unwrap();
                    // the writer keeps its lock until the reader is done: a reader that needed it would wait here
                    done_rx
                        .recv_timeout(std::time::Duration::from_secs(20))
                        .map_err(|_| anyhow::anyhow!("the reader was blocked by the writer"))
                })
            })
        };
        started_rx.recv().unwrap();
        let total = readers
            .with(|c| players_page(c, &PlayersQuery::default()))
            .unwrap();
        assert_eq!(total["total"], 3);
        done_tx.send(()).unwrap();
        writer.join().unwrap().unwrap();
        // what the writer committed is visible to readers
        let n: i64 = readers
            .with(|c| Ok(c.query_row("SELECT count(*) FROM late", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(n, 1);
    }

    #[tokio::test]
    async fn answers_carry_timings_and_are_kept_until_the_data_changes() {
        let db = fixture::db();
        let app = router(Readers::new(&db, 2).unwrap());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!(
            "http://{}/api/players?sort=games",
            listener.local_addr().unwrap()
        );
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let http = reqwest::Client::new();
        let timing = |r: &reqwest::Response| {
            r.headers()
                .get_all("server-timing")
                .iter()
                .map(|v| v.to_str().unwrap().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };

        let first = http.get(&url).send().await.unwrap();
        let etag = first.headers()["etag"].to_str().unwrap().to_string();
        let t = timing(&first);
        assert!(
            t.contains("q0;desc=\"wait\"")
                && t.contains("desc=\"player_list\"")
                && t.contains("total;dur="),
            "{t}"
        );
        let body = first.text().await.unwrap();

        let again = http.get(&url).send().await.unwrap();
        assert!(timing(&again).contains("cache;dur=0"), "{}", timing(&again));
        assert_eq!(again.text().await.unwrap(), body);

        let revalidated = http
            .get(&url)
            .header("if-none-match", &etag)
            .send()
            .await
            .unwrap();
        assert_eq!(revalidated.status(), 304);

        // the writer was used: the old answer and its ETag are not good any more
        db.with(|_| Ok(())).unwrap();
        let fresh = http
            .get(&url)
            .header("if-none-match", &etag)
            .send()
            .await
            .unwrap();
        assert_eq!(fresh.status(), 200);
        assert!(!timing(&fresh).contains("cache"), "{}", timing(&fresh));
        assert_ne!(fresh.headers()["etag"].to_str().unwrap(), etag);

        // a bad request is a 400 and is not kept
        let bad = http
            .get(url.replace("sort=games", "sort=nope"))
            .send()
            .await
            .unwrap();
        assert_eq!(bad.status(), 400);
    }
}
