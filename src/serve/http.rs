//! HTTP request plumbing: optional shared-password access, client errors, SQL timing spans and the response cache.
use super::catalog::{Catalog, CATALOG};
use super::{Answers, Shared, ANSWERS_MAX};
use anyhow::Result;
use axum::{
    body::{to_bytes, Body},
    extract::{MatchedPath, Request, State},
    http::{
        header::{
            HeaderValue, AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH,
            WWW_AUTHENTICATE,
        },
        StatusCode,
    },
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use duckdb::Connection;
use serde_json::json;
use std::{cell::RefCell, sync::Arc, time::Instant};

/// Optional shared-password access (`PINKWARD_PASSWORD`, off by default): HTTP Basic authentication, any user name,
/// the password is the shared one.
pub(super) async fn basic_auth(req: Request, next: Next, password: &str) -> Response {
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
pub(super) struct BadRequest(pub(super) String);

impl std::fmt::Display for BadRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BadRequest {}

pub(super) struct AppError(anyhow::Error);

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
    pub(super) static SPANS: RefCell<Vec<(String, f64)>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn span(what: impl Into<String>, started: Instant) {
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let what = what.into();
    tracing::debug!("{ms:.1} ms: {what}");
    SPANS.with(|s| s.borrow_mut().push((what, ms)));
}

/// A response body with the SQL time it took, answered as `Server-Timing`.
pub(super) struct Timed<T>(pub(super) T, pub(super) Vec<(String, f64)>);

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
    pub(super) fn json(self) -> Timed<Json<T>> {
        Timed(Json(self.0), self.1)
    }
}

/// Clears the thread-local catalog even when the request panics.
struct CatalogGuard;

impl Drop for CatalogGuard {
    fn drop(&mut self) {
        CATALOG.with(|k| *k.borrow_mut() = None);
    }
}

/// Runs `f` on a reader connection, off the async threads, and returns its result with the SQL spans.
pub(super) async fn blocking<T: Send + 'static>(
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
            let _guard = CatalogGuard;
            f(c)
        });
        let spans = SPANS.with(|s| std::mem::take(&mut *s.borrow_mut()));
        value.map(|v| Timed(v, spans))
    })
    .await??)
}

/// Per route: the total time in the log and in `Server-Timing` (next to the SQL spans), and the answers kept while
/// the data has not changed (`ETag`: the browser's `If-None-Match` is answered without any query).
pub(super) async fn server_timing(State(api): State<Shared>, req: Request, next: Next) -> Response {
    let started = Instant::now();
    let path = req.uri().path().to_string();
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
    } else if let Some((body, content_type)) = cacheable
        .then(|| {
            let answers = api.answers.lock().expect("answers poisoned");
            answers
                .by_url
                .get(&url)
                .filter(|(v, _, _)| *v == version)
                .map(|(_, b, t)| (b.clone(), t.clone()))
        })
        .flatten()
    {
        served = "cache";
        let mut res = Response::new(Body::from(body));
        res.headers_mut().insert(CONTENT_TYPE, content_type);
        res
    } else {
        let res = next.run(req).await;
        if cacheable && res.status() == StatusCode::OK {
            let (parts, body) = res.into_parts();
            let content_type = parts
                .headers
                .get(CONTENT_TYPE)
                .cloned()
                .unwrap_or_else(|| HeaderValue::from_static("application/json"));
            match to_bytes(body, ANSWERS_MAX).await {
                Ok(bytes) => {
                    let mut answers = api.answers.lock().expect("answers poisoned");
                    if answers.bytes + bytes.len() > ANSWERS_MAX {
                        *answers = Answers::default();
                    }
                    answers.bytes += bytes.len();
                    answers
                        .by_url
                        .insert(url, (version, bytes.clone(), content_type));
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
        if path.starts_with("/api/plane") {
            if let Ok(v) = HeaderValue::from_str(&version.to_string()) {
                res.headers_mut().insert("x-pinkward-data", v);
            }
        }
    }
    res
}

fn path_is_api(route: &str) -> bool {
    route.starts_with("/api/")
}

#[cfg(test)]
mod tests {
    use super::super::router;
    use crate::db::Readers;
    use crate::metrics::fixture;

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
        db.write(|_| Ok(())).unwrap();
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
