//! The HTTP API and web server.
//!
//! Module map:
//! - `http`: password access, client errors, SQL timing spans and the response cache.
//! - `catalog`: the schema as the routes see it, periods, and JSON query helpers.
//! - `players`: the players page, its filters and the champions played list.
//! - `player`: a player's sheet and its parallel queries.
//! - `profile`: champion metric sheets, duos, rank history and the legacy player list.
//! - `tests`: tests spanning several modules.

mod catalog;
mod http;
mod player;
mod players;
mod profile;
#[cfg(test)]
mod tests;

use crate::metrics::since;
pub use catalog::{category_catalog, metric_catalog, rating_catalog};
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
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tower_http::services::{ServeDir, ServeFile};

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
        .route("/api/categories", get(categories))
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
