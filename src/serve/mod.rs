//! The HTTP API and web server.
//!
//! Module map:
//! - `http`: password access, client errors, SQL timing spans and the response cache.
//! - `catalog`: the schema as the routes see it, periods, and JSON query helpers.
//! - `players`: the players page, its filters and the champions played list.
//! - `player`: a player's sheet and its parallel queries.
//! - `profile`: champion metric sheets, duos, rank history and the legacy player list.
//! - `plane`: the binary, columnar player plane routes and the watchlist row lookup.
//! - `tests`: tests spanning several modules.

mod catalog;
mod http;
mod plane;
mod player;
mod players;
mod profile;
#[cfg(test)]
mod tests;

use crate::metrics::since;
pub use catalog::{category_catalog, metric_catalog, rating_catalog};
pub use plane::{
    plane_metric, plane_names, plane_puuid, plane_roster, plane_rows, PlaneMetricQuery,
    PlaneRowsQuery,
};
#[cfg(test)]
pub use player::player_detail;
pub use player::{player_detail_with, DetailQuery};
pub use players::{champions_played, players_page, ChampionsQuery, PeriodQuery, PlayersQuery};
#[cfg(test)]
pub use profile::list_players;
pub use profile::{champions, duos, rank_history};

use crate::{
    config::Config,
    db::{Db, Readers},
};
use anyhow::Result;
use axum::{
    body::Bytes,
    extract::{Path, Query, Request, State},
    http::{header::HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{any, get},
    Json, Router,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::Path as FsPath,
    sync::{Arc, Mutex},
};
use tower_http::{
    compression::CompressionLayer,
    services::{ServeDir, ServeFile},
};

use catalog::{period, Catalog};
use http::{basic_auth, blocking, server_timing, AppError, Timed};

/// A window of the precomputed periods (`metric_periods`); `longest` has no lower bound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Period {
    pub days: u32,
    pub longest: u32,
}

impl Period {
    pub(super) fn since(&self, col: &str) -> String {
        since(col, self.days, self.longest)
    }
}

/// Address the demo server and the shipped configuration listen on.
pub const DEFAULT_ADDR: &str = "0.0.0.0:8080";
/// The built front end, served by `serve` and `demo`.
pub const WEB_DIST: &str = "web/dist";

/// Connections reading in parallel: the API answers several requests at once while the writer keeps its own.
const READERS: usize = 6;

pub async fn run(cfg: Config, db: Db) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(&cfg.serve.addr).await?;
    tracing::info!("serving on {}", listener.local_addr()?);
    axum::serve(listener, router(Readers::new(&db, READERS)?)).await?;
    Ok(())
}

/// Serve the built front end with the sample snapshot: no configuration, database or Riot key.
pub async fn run_demo(addr: &str) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("serving the demo on {}", listener.local_addr()?);
    axum::serve(listener, demo_router(FsPath::new(WEB_DIST))).await?;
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
    /// Body and content type of each cached answer, tagged with the data version it was computed at.
    by_url: HashMap<String, (u64, Bytes, HeaderValue)>,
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
    let app = Router::new()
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
        .route("/api/categories", get(categories))
        .route("/api/ratings", get(ratings))
        .route("/api/plane", get(plane_roster_route))
        .route("/api/plane/metric", get(plane_metric_route))
        .route("/api/plane/names", get(plane_names_route))
        .route("/api/plane/puuid/{row}", get(plane_puuid_route))
        .route("/api/plane/rows", get(plane_rows_route))
        .layer(middleware::from_fn_with_state(db.clone(), server_timing))
        .with_state(db);
    let app = with_dist(app, FsPath::new(WEB_DIST));
    // Outermost: the cache keeps the bodies uncompressed, and each client gets the encoding it accepts.
    protect(app.layer(CompressionLayer::new()))
}

/// Serves the built front end and its SPA fallback when `dist` exists.
fn with_dist(app: Router, dist: &FsPath) -> Router {
    if dist.is_dir() {
        app.fallback_service(ServeDir::new(dist).fallback(ServeFile::new(dist.join("index.html"))))
    } else {
        app
    }
}

/// Optional shared-password access (`PINKWARD_PASSWORD`), on the whole instance.
fn protect(app: Router) -> Router {
    if let Some(password) = std::env::var("PINKWARD_PASSWORD")
        .ok()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
    {
        app.layer(middleware::from_fn(move |req: Request, next: Next| {
            let password = password.clone();
            async move { basic_auth(req, next, &password).await }
        }))
    } else {
        app
    }
}

const DEMO_META: &str = r#"<meta name="pinkward-mode" content="demo">"#;

fn demo_meta(html: &str) -> String {
    match html.find("</head>") {
        Some(i) => format!("{}  {DEMO_META}\n{}", &html[..i], &html[i..]),
        None => format!("{DEMO_META}\n{html}"),
    }
}

#[derive(Clone)]
struct DemoState {
    index: Arc<Option<String>>,
}

async fn demo_index(State(state): State<DemoState>) -> Response {
    match state.index.as_ref() {
        Some(html) => Html(html.clone()).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            "web/dist/index.html is missing; build the front end first\n",
        )
            .into_response(),
    }
}

async fn demo_health() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "mode": "demo",
        "ok": true,
        "problems": [],
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

async fn demo_api_not_found() -> (StatusCode, Json<Value>) {
    (
        StatusCode::NOT_FOUND,
        Json(json!({ "error": "not available in demo" })),
    )
}

/// The demo router: the built front with the mode meta, `/api/health`, and a 404 for every other API route.
pub fn demo_router(dist: &FsPath) -> Router {
    let index = std::fs::read_to_string(dist.join("index.html"))
        .ok()
        .map(|html| demo_meta(&html));
    let state = DemoState {
        index: Arc::new(index),
    };
    let mut app = Router::new()
        .route("/api/health", get(demo_health))
        .route("/api/{*rest}", any(demo_api_not_found))
        .route("/api", any(demo_api_not_found))
        .route("/api/", any(demo_api_not_found))
        .route("/", get(demo_index))
        .route("/index.html", get(demo_index))
        .with_state(state.clone());
    if dist.is_dir() {
        let fallback = Router::new().fallback(get(demo_index)).with_state(state);
        app = app.fallback_service(
            ServeDir::new(dist)
                .append_index_html_on_directories(false)
                .fallback(fallback),
        );
    }
    protect(app)
}

async fn health() -> Json<Value> {
    let mut report = crate::health::report();
    report["riot_key"] = json!(crate::riot::key_health());
    Json(report)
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

async fn categories(State(db): State<Shared>) -> Result<Timed<Json<Value>>, AppError> {
    Ok(blocking(db, category_catalog).await?.json())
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

fn octet(bytes: Vec<u8>) -> Response {
    let mut res = bytes.into_response();
    res.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    res
}

async fn plane_roster_route(
    State(db): State<Shared>,
    Query(q): Query<PeriodQuery>,
) -> Result<Timed<Response>, AppError> {
    let Timed(bytes, spans) = blocking(db, move |c| plane_roster(c, q.period.as_deref())).await?;
    Ok(Timed(octet(bytes), spans))
}

async fn plane_metric_route(
    State(db): State<Shared>,
    Query(q): Query<PlaneMetricQuery>,
) -> Result<Timed<Response>, AppError> {
    let Timed(found, spans) = blocking(db, move |c| {
        let metric = q.metric.as_deref().unwrap_or("");
        plane_metric(c, q.period.as_deref(), metric)
    })
    .await?;
    let res = match found {
        Some(bytes) => octet(bytes),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "unknown metric" })),
        )
            .into_response(),
    };
    Ok(Timed(res, spans))
}

async fn plane_names_route(
    State(db): State<Shared>,
    Query(q): Query<PeriodQuery>,
) -> Result<Timed<Response>, AppError> {
    let Timed(bytes, spans) = blocking(db, move |c| plane_names(c, q.period.as_deref())).await?;
    Ok(Timed(octet(bytes), spans))
}

async fn plane_rows_route(
    State(db): State<Shared>,
    Query(q): Query<PlaneRowsQuery>,
) -> Result<Timed<Response>, AppError> {
    let Timed(rows, spans) = blocking(db, move |c| {
        plane_rows(c, q.period.as_deref(), q.puuids.as_deref().unwrap_or(""))
    })
    .await?;
    Ok(Timed(Json(json!({ "rows": rows })).into_response(), spans))
}

async fn plane_puuid_route(
    State(db): State<Shared>,
    Path(row): Path<String>,
    Query(q): Query<PeriodQuery>,
) -> Result<Timed<Response>, AppError> {
    let Timed(found, spans) =
        blocking(db, move |c| plane_puuid(c, q.period.as_deref(), &row)).await?;
    let res = match found {
        Some(puuid) => Json(json!({ "puuid": puuid })).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "unknown player" })),
        )
            .into_response(),
    };
    Ok(Timed(res, spans))
}

#[cfg(test)]
mod demo_tests {
    use super::demo_router;

    #[tokio::test]
    async fn demo_serves_the_front_with_its_mode_and_health() {
        let dir = std::env::temp_dir().join(format!(
            "pinkward-demo-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("index.html"),
            "<!doctype html><html><head><title>Pinkward</title></head><body><div id=\"root\"></div></body></html>",
        )
        .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let app = demo_router(&dir);
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let http = reqwest::Client::new();

        let index = http.get(format!("{url}/")).send().await.unwrap();
        assert_eq!(index.status(), 200);
        let html = index.text().await.unwrap();
        assert!(
            html.contains(r#"<meta name="pinkward-mode" content="demo">"#),
            "{html}"
        );

        let route = http.get(format!("{url}/player/foo")).send().await.unwrap();
        assert_eq!(route.status(), 200);
        assert!(route
            .text()
            .await
            .unwrap()
            .contains(r#"<meta name="pinkward-mode" content="demo">"#));

        let health = http.get(format!("{url}/api/health")).send().await.unwrap();
        assert_eq!(health.status(), 200);
        let body: serde_json::Value = serde_json::from_str(&health.text().await.unwrap()).unwrap();
        assert_eq!(body["status"], "ok");
        assert_eq!(body["mode"], "demo");
        assert_eq!(body["ok"], true);
        assert_eq!(body["problems"], serde_json::json!([]));

        let players = http.get(format!("{url}/api/players")).send().await.unwrap();
        assert_eq!(players.status(), 404);
        let api = http.get(format!("{url}/api/")).send().await.unwrap();
        assert_eq!(api.status(), 404);

        server.abort();
        let _ = tokio::fs::remove_dir_all(&dir).await;
    }
}
