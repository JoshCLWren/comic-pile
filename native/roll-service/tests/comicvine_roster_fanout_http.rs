#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed provider-roster pagination regressions for the native
//! `/api/v2/comicvine/*` reads: complete multi-page assembly and bounded
//! four-at-a-time fan-out.

mod common;

use axum::{body::Body, http::StatusCode};
use comicpile_roll_service::outbound::{
    OutboundError, OutboundFuture, OutboundHttp, OutboundRequest, OutboundResponse,
};
use common::*;
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

fn roster_page(volume: i32, first_id: i32, count: i32, total: Option<i32>) -> Value {
    let results: Vec<Value> = (first_id..first_id + count)
        .map(|id| json!({"id": id, "issue_number": id.to_string(), "volume": {"id": volume}}))
        .collect();
    let mut page = json!({ "results": results });
    if let Some(total) = total {
        page["number_of_total_results"] = json!(total);
    }
    page
}

#[tokio::test]
async fn rosters_beyond_one_thousand_rows_are_fetched_completely() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-roster").await;
    set_key(true);
    // 1250 rows with a reported total: 13 pages, not 10.
    for page in 0..13 {
        let count = if page == 12 { 50 } else { 100 };
        provider_ok(&state, roster_page(77, page * 100 + 1, count, Some(1250)));
    }
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/series/77/issues?series_name=Big",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["issues"].as_array().unwrap().len(), 1250);
    // Omitted total: walk forward until a short page.
    provider_ok(&state, roster_page(78, 1, 100, None));
    provider_ok(&state, roster_page(78, 101, 30, None));
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/series/78/issues?series_name=NoTotal",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["issues"].as_array().unwrap().len(), 130);
    let offsets: Vec<String> = fake(&state)
        .calls()
        .iter()
        .rev()
        .take(2)
        .map(|c| {
            c.path
                .split("offset=")
                .nth(1)
                .unwrap()
                .split('&')
                .next()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(offsets, ["100", "0"]);
}

/// Order-independent fake ComicVine: `/issues` pages are synthesized from the
/// request's `offset`, so concurrent page fetches cannot receive each other's
/// payloads. Every response yields to the scheduler once before resolving,
/// and the fake records the peak number of page requests in flight.
struct PagedComicVine {
    volume: i32,
    total: usize,
    /// Offset whose page is returned without a `results` list.
    malformed_offset: Option<usize>,
    in_flight: Arc<AtomicUsize>,
    peak: AtomicUsize,
    offsets: std::sync::Mutex<Vec<usize>>,
}

impl PagedComicVine {
    fn new(volume: i32, total: usize, malformed_offset: Option<usize>) -> Arc<Self> {
        Arc::new(Self {
            volume,
            total,
            malformed_offset,
            in_flight: Arc::new(AtomicUsize::new(0)),
            peak: AtomicUsize::new(0),
            offsets: std::sync::Mutex::new(Vec::new()),
        })
    }

    fn payload(&self, path: &str) -> Value {
        if path.starts_with(&format!("/api/volume/4050-{}/?", self.volume)) {
            return json!({"status_code": 1, "error": "OK", "results": {"id": self.volume, "name": "Paged"}});
        }
        let offset: usize = path
            .split('&')
            .find_map(|part| part.strip_prefix("offset="))
            .unwrap()
            .parse()
            .unwrap();
        self.offsets.lock().unwrap().push(offset);
        if Some(offset) == self.malformed_offset {
            return json!({"status_code": 1, "error": "OK", "number_of_total_results": self.total});
        }
        let end = (offset + 100).min(self.total);
        let results: Vec<Value> = (offset..end)
            .map(|n| json!({"id": 500_000 + n, "issue_number": (n + 1).to_string(), "volume": {"id": self.volume}}))
            .collect();
        json!({"status_code": 1, "error": "OK", "number_of_total_results": self.total, "results": results})
    }
}

impl OutboundHttp for PagedComicVine {
    fn send(&self, _host: &str, request: OutboundRequest) -> OutboundFuture {
        let body = self.payload(&request.path).to_string();
        // Only roster pages count toward the fan-out peak; the overlapping
        // volume read is a separate provider call.
        let page = request.path.starts_with("/api/issues/");
        if page {
            let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(now, Ordering::SeqCst);
        }
        let counter = Arc::clone(&self.in_flight);
        Box::pin(async move {
            tokio::task::yield_now().await;
            if page {
                counter.fetch_sub(1, Ordering::SeqCst);
            }
            Ok::<_, OutboundError>(OutboundResponse {
                status: http::StatusCode::OK,
                headers: http::HeaderMap::new(),
                body: Body::from(body),
            })
        })
    }

    fn is_fake(&self) -> bool {
        true
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

async fn paged_state(prefix: &str, fake: &Arc<PagedComicVine>) -> Session {
    let outbound: Arc<dyn OutboundHttp> = fake.clone();
    setup_user_with(prefix, 2, Some(outbound)).await
}

fn issue_numbers(body: &Value) -> Vec<String> {
    body.as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["issue_number"].as_str().unwrap().to_owned())
        .collect()
}

/// Python `fetch_volume_issues` fetches the first page alone, then the
/// remaining fixed offsets four at a time. A 1,250-row roster is 13 pages: the
/// 12 remaining pages must overlap (peak 4 in flight, never more), and the
/// rows must come back complete and in offset order on both roster readers
/// (series issues and volume resolve).
#[tokio::test]
async fn roster_pages_are_fetched_four_at_a_time_in_offset_order() {
    let paged = PagedComicVine::new(77, 1250, None);
    let (state, token, csrf, _user, _guard) = paged_state("cvv2-fanout", &paged).await;
    set_key(true);
    let expected: Vec<String> = (1..=1250).map(|n| n.to_string()).collect();
    let (status, body) = send(
        &state,
        get("/api/v2/comicvine/series/77/issues", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["series_name"], "Paged");
    assert_eq!(
        issue_numbers(&body["issues"]),
        expected,
        "pages are assembled in offset order"
    );
    assert_eq!(
        paged.peak.load(Ordering::SeqCst),
        4,
        "remaining pages are fetched concurrently, at most four at a time"
    );
    let mut offsets = paged.offsets.lock().unwrap().clone();
    assert_eq!(offsets[0], 0, "the first page is fetched alone first");
    offsets.sort_unstable();
    assert_eq!(offsets, (0..13).map(|page| page * 100).collect::<Vec<_>>());

    // The volume resolve reads the same roster (served from the cache here,
    // so no further page requests).
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/resolve?input=https%3A%2F%2Fcomicvine.gamespot.com%2Fx%2F4050-77%2F",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["volume"]["name"], "Paged");
    assert_eq!(issue_numbers(&body["issues"]), expected);
    assert_eq!(paged.offsets.lock().unwrap().len(), 13);
}

/// Python `_fetch_volume_issue_page` raises on a page without a `results`
/// list. A malformed later page fails the whole roster rather than
/// truncating it (#4635551195): the browse route degrades to an empty roster
/// (Python catches the error there) instead of answering the first 100 rows.
#[tokio::test]
async fn malformed_roster_pages_fail_the_roster_instead_of_truncating_it() {
    let paged = PagedComicVine::new(88, 200, Some(100));
    let (state, token, csrf, _user, _guard) = paged_state("cvv2-malformed", &paged).await;
    set_key(true);
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/series/88/issues?series_name=Named",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["series_name"], "Named");
    assert_eq!(body["issues"], json!([]));
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/resolve?input=https%3A%2F%2Fcomicvine.gamespot.com%2Fx%2F4050-88%2F",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["volume"]["name"], "Paged");
    assert_eq!(body["issues"], json!([]));
}

/// A roster page without a `results` list fails the whole series import
/// instead of importing a truncated roster: no thread is written, and the
/// browse read degrades to an empty roster.
#[tokio::test]
async fn malformed_roster_pages_fail_instead_of_truncating_the_import() {
    let paged = PagedComicVine::new(88, 200, Some(100));
    let (state, token, csrf, user_id, _guard) = paged_state("cvv2-malformed", &paged).await;
    set_key(true);
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 88})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{body:?}");
    assert_eq!(
        body["detail"],
        json!({"code": "provider_failure", "message": "Failed to fetch series issues: ComicVineError"})
    );
    let conn = state.pool.get().await.unwrap();
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 0, "a failed roster creates no thread or issues");
    drop(conn);
    let (status, body) = send(
        &state,
        call(
            "GET",
            "/api/v2/comicvine/series/88/issues?series_name=Named",
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["series_name"], "Named");
    assert_eq!(body["issues"], json!([]));
}
