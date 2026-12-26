//! #7944: a rating save that is cut off must be safe to send again.
//!
//! Each test sends a real Roll rating through the ingress and a proxy that
//! breaks the connection at an exact point, then sends the same request again
//! with the same key, as the browser does.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/commit_fault_proxy.rs"]
mod commit_fault_proxy;
#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::{
    body::to_bytes,
    extract::Request,
    http::{HeaderValue, StatusCode},
    Router,
};
use comicpile_roll_service::{
    config::Config,
    dice_state::DICE_LADDER,
    ingress::{dispatch_router, ingress_app_with_dispatch, BuildInfo},
    router, test_support,
};
use commit_fault_proxy::{CommitFaultProxy, Fault};
use serde_json::{json, Value};
use snapshot_loads::Library;
use std::{
    io::{self, Write},
    sync::{Arc, Mutex},
};
use tower::ServiceExt;

const BUILD: BuildInfo = BuildInfo {
    revision: "test",
    compiler: "test",
    lock_sha256: "test",
    package: "test",
    version: "test",
};
const PHASES: [&str; 7] = [
    "db_acquire_ms",
    "db_probe_ms",
    "db_lock_ms",
    "db_snapshot_ms",
    "evaluate_ms",
    "db_sql_ms",
    "db_commit_ms",
];

/// A Roll rating writes its die step as a companion `rate` row. Only the rating
/// itself carries the command key.
const DIE_STEP: &str = "(context->>'issue_command_key' IS NULL)";

/// Collects the JSON log lines the service writes during one test.
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Logs {
    fn subscribe(&self) -> tracing::subscriber::DefaultGuard {
        let sink = self.clone();
        tracing::subscriber::set_default(
            tracing_subscriber::fmt()
                .json()
                .with_writer(move || sink.clone())
                .finish(),
        )
    }

    /// The one `request completed` line that carries this request ID.
    fn completion(&self, request_id: &str) -> Value {
        let logs = self.0.lock().unwrap();
        let mut lines = std::str::from_utf8(&logs)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap()["fields"].clone())
            .filter(|line| line["message"] == "request completed")
            .filter(|line| line["request_id"] == request_id);
        let line = lines.next().expect("one completion line");
        assert!(lines.next().is_none(), "exactly one line per request");
        line
    }
}

/// Everything one Roll rating may change, read straight from PostgreSQL.
#[derive(Clone, Debug, PartialEq)]
struct Saved {
    die: i32,
    die_steps: i64,
    ratings: Vec<f64>,
    undo_points: i64,
    issue_status: String,
    issues_remaining: i32,
    /// Series in queue order.
    queue: Vec<i32>,
    receipt: Option<Value>,
}

/// The library, the issue Roll offered from it, and a service whose
/// database connections run through the fault proxy.
struct Rating {
    library: Library,
    proxy: CommitFaultProxy,
    app: Router,
    thread_id: i32,
    issue_id: i32,
    body: Value,
}

impl Rating {
    /// Keep the first `series` of the library. Only the byte measurement needs
    /// all of them; the others test behavior and stay fast.
    async fn start(series: i32, rating: f64, request_timeout_ms: u64) -> Self {
        let library = Library::start().await;
        let db = library.state().pool.get().await.unwrap();
        db.execute(
            "DELETE FROM threads WHERE user_id=$1 AND queue_position > $2",
            &[&library.user_id(), &series],
        )
        .await
        .unwrap();
        drop(db);
        let offer = json!({"idempotency_key": "7944-roll-offer"});
        let offered = library
            .send(library.request("POST", "/api/v2/roll/offer", Some(&offer)))
            .await;
        assert_eq!(offered.status, StatusCode::OK, "{}", offered.body);
        let id = |name: &str| i32::try_from(offered.body[name].as_i64().unwrap()).unwrap();

        // Seat the offered series fifth, so its move to the front is visible.
        let db = library.state().pool.get().await.unwrap();
        db.execute(
            "UPDATE threads t SET queue_position = seat.position
             FROM (SELECT id, row_number() OVER (
                       ORDER BY CASE WHEN id=$2 THEN 4.5 ELSE rank END) AS position
                   FROM (SELECT id, row_number() OVER (
                             ORDER BY id=$2, queue_position) AS rank
                         FROM threads WHERE user_id=$1) others) seat
             WHERE seat.id = t.id",
            &[&library.user_id(), &id("thread_id")],
        )
        .await
        .unwrap();
        drop(db);

        let proxy = CommitFaultProxy::start(&test_support::database_url().await).await;
        let config = Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(proxy.url().into()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some(request_timeout_ms.to_string()),
            _ => None,
        })
        .unwrap();
        let inner = router(Arc::new(test_support::test_app_state(config)));
        let app = ingress_app_with_dispatch(BUILD, move |request: Request| {
            dispatch_router(inner.clone(), request)
        });
        Self {
            thread_id: id("thread_id"),
            issue_id: id("issue_id"),
            body: json!({
                "status": "read",
                "rating": rating,
                "source": "roll_offer",
                "idempotency_key": "7944-rating-save",
            }),
            library,
            proxy,
            app,
        }
    }

    /// Send the rating. Every call is the same request with the same key.
    async fn save(&self, request_id: &'static str) -> (StatusCode, Value) {
        let path = format!("/api/v2/issues/{}", self.issue_id);
        let mut request = self.library.request("PATCH", &path, Some(&self.body));
        request
            .headers_mut()
            .insert("x-vercel-id", HeaderValue::from_static(request_id));
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn saved(&self) -> Saved {
        let user = self.library.user_id();
        let die = self.library.get("/api/v2/roll/die-state").await.body;
        let db = self.library.state().pool.get().await.unwrap();
        let counts = db
            .query_one(
                &format!(
                    "SELECT (SELECT count(*) FROM events
                         WHERE user_id=$1 AND type='rate' AND {DIE_STEP}),
                        (SELECT count(*) FROM snapshots WHERE user_id=$1),
                        i.status, t.issues_remaining
                 FROM issues i JOIN threads t ON t.id=i.thread_id WHERE i.id=$2"
                ),
                &[&user, &self.issue_id],
            )
            .await
            .unwrap();
        let ratings = db
            .query(
                &format!(
                    "SELECT rating, context->>'issue_command_receipt' FROM events
                 WHERE user_id=$1 AND type='rate' AND NOT {DIE_STEP} ORDER BY id"
                ),
                &[&user],
            )
            .await
            .unwrap();
        let queue = db
            .query(
                "SELECT id FROM threads WHERE user_id=$1 ORDER BY queue_position, id",
                &[&user],
            )
            .await
            .unwrap();
        Saved {
            die: i32::try_from(die["die"].as_i64().expect("current die")).unwrap(),
            die_steps: counts.get(0),
            ratings: ratings.iter().map(|row| row.get(0)).collect(),
            undo_points: counts.get(1),
            issue_status: counts.get(2),
            issues_remaining: counts.get(3),
            queue: queue.iter().map(|row| row.get(0)).collect(),
            receipt: ratings
                .last()
                .map(|row| serde_json::from_str(row.get(1)).unwrap()),
        }
    }

    /// `after` is `before` plus this rating exactly once: the die one step
    /// down, the series first in the queue, and every other series in order.
    fn assert_saved_once(&self, before: &Saved, after: &Saved) {
        let step = DICE_LADDER.iter().position(|die| *die == before.die);
        let mut queue = before.queue.clone();
        queue.retain(|thread| *thread != self.thread_id);
        queue.insert(0, self.thread_id);
        assert_eq!(before.queue[4], self.thread_id, "the series starts fifth");
        let expected = Saved {
            die: DICE_LADDER[step.unwrap() - 1],
            die_steps: before.die_steps + 1,
            ratings: vec![self.body["rating"].as_f64().unwrap()],
            undo_points: before.undo_points + 1,
            issue_status: "read".into(),
            issues_remaining: before.issues_remaining - 1,
            queue,
            receipt: after.receipt.clone(),
        };
        assert_eq!(*after, expected);
        let receipt = after.receipt.as_ref().expect("stored receipt");
        assert_eq!(receipt["issue"]["issue_id"], self.issue_id);
        assert_eq!(receipt["final_rating"], self.body["rating"]);
        assert_eq!(receipt["die_after"], after.die);
    }
}

/// The HTTP response includes handler-attached hydration fields (last_read,
/// die_state, pool_version) that are not part of the stored idempotency
/// receipt. The fault-tolerance contract is the write receipt; hydration is
/// covered by issue_read_rate_hydration_7512_http.rs.
fn assert_response_matches_stored_receipt(body: &Value, receipt: &Value) {
    let mut without_hydration = body.clone();
    if let Some(obj) = without_hydration.as_object_mut() {
        obj.remove("die_state");
        obj.remove("last_read");
        obj.remove("pool_version");
    }
    assert_eq!(&without_hydration, receipt);
}
#[tokio::test]
async fn a_save_that_fails_before_commit_is_saved_once_by_the_retry() {
    let rating = Rating::start(30, 4.5, 10_000).await;
    let before = rating.saved().await;

    rating.proxy.arm(Fault::BeforeCommit);
    let (status, body) = rating.save("cut-before-commit").await;
    assert!(rating.proxy.has_fired(), "the commit was cut off");
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(rating.saved().await, before, "nothing was saved");

    let (status, body) = rating.save("retry-before-commit").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["replayed"], false, "the retry is the first real save");
    let after = rating.saved().await;
    rating.assert_saved_once(&before, &after);
    assert_response_matches_stored_receipt(&body, after.receipt.as_ref().unwrap());
}

#[tokio::test]
async fn a_save_whose_answer_is_lost_after_commit_is_not_applied_twice() {
    let rating = Rating::start(30, 4.5, 10_000).await;
    let before = rating.saved().await;

    rating.proxy.arm(Fault::AfterCommit);
    let (status, body) = rating.save("cut-after-commit").await;
    assert!(rating.proxy.has_fired(), "the commit answer was lost");
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    let after = rating.saved().await;
    rating.assert_saved_once(&before, &after);

    let (status, mut body) = rating.save("retry-after-commit").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["replayed"], true, "the retry gets the first receipt");
    assert_eq!(rating.saved().await, after, "the retry changed nothing");
    body["replayed"] = false.into();
    assert_response_matches_stored_receipt(&body, after.receipt.as_ref().unwrap());
}

/// The incident's open question was where the 10 s went. Hold the series row
/// so the save runs out of time on a lock, and read the answer from the log.
#[tokio::test]
async fn a_save_that_runs_out_of_time_logs_the_phase_that_used_it() {
    let rating = Rating::start(30, 4.5, 2_000).await;
    let before = rating.saved().await;
    let logs = Logs::default();
    let _guard = logs.subscribe();

    let mut other = rating.library.state().pool.get().await.unwrap();
    let writer = other.transaction().await.unwrap();
    writer
        .execute(
            "SELECT id FROM threads WHERE id=$1 FOR UPDATE",
            &[&rating.thread_id],
        )
        .await
        .unwrap();
    let (status, body) = rating.save("stuck-on-a-lock").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    writer.rollback().await.unwrap();

    let line = logs.completion("stuck-on-a-lock");
    assert_eq!(line["status"], 503);
    let longest = PHASES.iter().max_by_key(|phase| line[**phase].as_u64());
    assert_eq!(longest, Some(&"db_lock_ms"), "{line}");
    assert!(line.get("db_commit_ms").is_none(), "{line}");

    assert_eq!(rating.saved().await, before, "nothing was saved");
    let (status, body) = rating.save("retry-after-the-lock").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    rating.assert_saved_once(&before, &rating.saved().await);
}

/// A low rating also places the series behind the roll pool, so it reads the
/// full snapshot; a high one reads only the blocking inputs. Bytes are recorded,
/// not capped: #7979 and the other #7616 children lower them.
#[tokio::test]
async fn a_large_library_save_reports_every_phase_and_its_bytes() {
    let mut rating = Rating::start(snapshot_loads::SERIES, 1.0, 60_000).await;
    let logs = Logs::default();
    let _guard = logs.subscribe();

    for (request_id, value) in [("low-rating", 1.0), ("high-rating", 4.5)] {
        rating.body["rating"] = value.into();
        rating.body["idempotency_key"] = format!("7944-{request_id}").into();
        let start = rating.proxy.bytes_from_database();
        let (status, body) = rating.save(request_id).await;
        let wire_bytes = rating.proxy.bytes_from_database() - start;
        assert_eq!(status, StatusCode::OK, "{body}");

        let line = logs.completion(request_id);
        eprintln!("#7944 {request_id}: wire_bytes={wire_bytes} {line}");
        let phases = PHASES.map(|phase| line[phase].as_u64().expect(phase));
        let elapsed = line["elapsed_ms"].as_u64().unwrap();
        assert!(phases.iter().sum::<u64>() <= elapsed, "{line}");
        assert_eq!(line["db_snapshot_queries"], 1, "{line}");
        let snapshot_bytes = line["db_snapshot_result_bytes"].as_u64().unwrap();
        assert!(wire_bytes >= snapshot_bytes, "{line}");
    }
}
