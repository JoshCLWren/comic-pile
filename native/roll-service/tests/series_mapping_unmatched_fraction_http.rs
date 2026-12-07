#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #5434 partial-mapping HTTP regression: an unmatched fractional issue
//! never blocks its siblings; approved ids and covers read back through
//! the card contract; missing artwork never rolls back an identity.
//! Requires `RUST_ROLL_TEST_DATABASE_URL`.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const PREVIEW_URI: &str = "/api/v2/seriesMappings:preview";
const COMMIT_URI: &str = "/api/v2/series-mapping-commits";
const CARDS_URI: &str = "/api/v2/issues/cards";

struct Ctx {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    thread_id: i32,
    issue_ids: Vec<i32>,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

/// Create an authenticated test reader directly with a minted access token.
async fn create_reader(state: &Arc<AppState>, label: &str) -> (String, String, i32) {
    let username = format!("{label}-{}-{}", std::process::id(), unique_suffix());
    let connection = state.pool.get().await.unwrap();
    connection
        .execute(
            "INSERT INTO users (username, created_at) VALUES ($1, NOW())",
            &[&username],
        )
        .await
        .unwrap();
    let user_id: i32 = connection
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let key =
        jsonwebtoken::EncodingKey::from_secret(test_support::TEST_JWT_SECRET.as_bytes()).unwrap();
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &json!({
            "sub": username,
            "jti": format!("jti-{}", unique_suffix()),
            "type": "access",
            "exp": now + 3600
        }),
        &key,
    )
    .unwrap();
    (token, format!("csrf-{}", unique_suffix()), user_id)
}

/// Seed a thread whose issues carry reader-chosen labels (#5434 fixtures).
async fn seed_thread(
    state: &Arc<AppState>,
    user_id: i32,
    title: &str,
    numbers: &[&str],
) -> (i32, Vec<i32>) {
    let connection = state.pool.get().await.unwrap();
    let thread_id: i32 = connection
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  status, manual_creator_credits, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, 0, 1, 'active', '[]'::json, false, false, false, NOW())
             RETURNING id",
            &[&user_id, &title],
        )
        .await
        .unwrap()
        .get(0);
    let mut issue_ids = Vec::with_capacity(numbers.len());
    for (index, number) in numbers.iter().enumerate() {
        let label = (*number).to_string();
        let position = index as i32 + 1;
        let issue_id: i32 = connection
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, position, status, created_at)
                 VALUES ($1, $2, $3, 'unread', NOW()) RETURNING id",
                &[&thread_id, &label, &position],
            )
            .await
            .unwrap()
            .get(0);
        issue_ids.push(issue_id);
    }
    (thread_id, issue_ids)
}

async fn setup(label: &str, thread_title: &str, numbers: &[&str]) -> Ctx {
    let state = test_support::test_state(1)
        .await
        .expect("disposable PostgreSQL required");
    let guard = test_support::reset_for_test(&state).await;
    let (token, csrf, user_id) = create_reader(&state, label).await;
    let (thread_id, issue_ids) = seed_thread(&state, user_id, thread_title, numbers).await;
    Ctx {
        state,
        token,
        csrf,
        thread_id,
        issue_ids,
        _guard: guard,
    }
}

fn volume_fixture(external_id: &str, name: &str, issue_count: i32) -> Value {
    json!({
        "id": external_id,
        "name": name,
        "publisher": {"name": "DC Comics"},
        "start_year": 1980,
        "count_of_issues": issue_count,
        "site_detail_url": format!("https://comicvine.gamespot.com/volume/{external_id}/"),
        "image": null,
    })
}

/// Roster entry; only `with_cover` entries carry artwork (#5434 A50).
fn roster_entry(external_id: &str, number: &str, provider_id: i64, with_cover: bool) -> Value {
    let mut metadata = json!({
        "name": format!("Issue {number}"),
        "issue_number": number,
    });
    if with_cover {
        metadata["image"] = json!({
            "medium_url": format!("https://comicvine.example/{external_id}/{number}.jpg")
        });
    }
    json!({
        "issue_id": provider_id,
        "issue_number": number,
        "title": format!("Issue {number}"),
        "thread_id": null,
        "thread_title": null,
        "current_mapping_status": "unresolved",
        "provider": "comicvine",
        "external_id": format!("{external_id}-issue-{number}"),
        "classification": "unresolved",
        "_roster_only": true,
        "_provider_metadata": metadata,
    })
}

async fn post_json(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", csrf)
                .header(header::COOKIE, format!("csrf_token={csrf}"))
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn preview(ctx: &Ctx, external_id: &str) -> (StatusCode, Value) {
    post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        PREVIEW_URI,
        json!({
            "origin_issue_id": ctx.issue_ids[0],
            "provider": "comicvine",
            "provider_series_external_id": external_id,
            "scope_mode": "queue_thread_bootstrap",
        }),
    )
    .await
}

async fn commit(
    ctx: &Ctx,
    preview_token: &str,
    key: &str,
    approved: Vec<String>,
) -> (StatusCode, Value) {
    post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        COMMIT_URI,
        json!({
            "preview_token": preview_token,
            "idempotency_key": key,
            "approved_row_ids": approved,
        }),
    )
    .await
}

async fn cards(ctx: &Ctx, issue_ids: Vec<i32>) -> (StatusCode, Value) {
    post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        CARDS_URI,
        json!({ "issue_ids": issue_ids }),
    )
    .await
}

fn default_selected_row_ids(body: &Value) -> Vec<String> {
    body["rows"]
        .as_array()
        .expect("preview rows")
        .iter()
        .filter(|row| row["default_selected"] == json!(true))
        .map(|row| row["row_id"].as_str().expect("row id").to_owned())
        .collect()
}

fn confirmed_ids(body: &Value) -> Vec<i32> {
    let mut ids: Vec<i32> = body["confirmed_issue_ids"]
        .as_array()
        .expect("confirmed ids")
        .iter()
        .map(|value| value.as_i64().expect("issue id") as i32)
        .collect();
    ids.sort_unstable();
    ids
}

fn safe_row_for(body: &Value, issue_id: i32) -> String {
    body["rows"]
        .as_array()
        .expect("preview rows")
        .iter()
        .find(|row| row["issue_id"] == json!(issue_id) && row["default_selected"] == json!(true))
        .unwrap_or_else(|| panic!("safe row for issue {issue_id}: {body}"))
        .get("row_id")
        .and_then(Value::as_str)
        .expect("row id")
        .to_owned()
}

fn card_item(body: &Value, issue_id: i32) -> &Value {
    body["items"]
        .as_array()
        .expect("card items")
        .iter()
        .find(|item| item["issue_id"] == json!(issue_id))
        .unwrap_or_else(|| panic!("card for issue {issue_id}: {body}"))
}

/// #5434 A25-A31/A29/A50: the roster has no #1/2; siblings commit while
/// the fraction stays unmapped; ids and covers read back through the live
/// card contract; an identical replay writes nothing new.
#[tokio::test]
async fn unmatched_fraction_commits_siblings_and_reads_back_on_cards() {
    let ctx = setup("frac-unmatched", "Half Unmatched", &["1", "1/2", "2"]).await;
    let volume = "4050-5434-half-unmatched";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "Half Unmatched", 2),
        vec![
            roster_entry(volume, "1", 605_001, true),
            roster_entry(volume, "2", 605_002, false),
        ],
    );

    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(body["counts"]["safe_exact_match"], json!(2), "{body}");
    assert_eq!(body["counts"]["unresolved"], json!(1), "{body}");
    let half_row = body["rows"]
        .as_array()
        .expect("preview rows")
        .iter()
        .find(|row| row["issue_id"] == json!(ctx.issue_ids[1]))
        .expect("fractional row");
    assert_eq!(half_row["classification"], "unresolved", "{half_row}");
    assert_eq!(half_row["default_selected"], json!(false), "{half_row}");
    assert_eq!(half_row["proposed_mapping"], json!(false), "{half_row}");

    let preview_token = body["preview_token"].as_str().expect("token").to_string();
    let approved = default_selected_row_ids(&body);
    assert_eq!(approved.len(), 2, "{body}");
    let (status, committed) = commit(&ctx, &preview_token, "a25-unmatched", approved.clone()).await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    let mut expected = vec![ctx.issue_ids[0], ctx.issue_ids[2]];
    expected.sort_unstable();
    assert_eq!(confirmed_ids(&committed), expected, "{committed}");
    let needs_review: Vec<i64> = committed["needs_review_issue_ids"]
        .as_array()
        .expect("needs review ids")
        .iter()
        .map(|value| value.as_i64().expect("issue id"))
        .collect();
    assert!(
        needs_review.contains(&(i64::from(ctx.issue_ids[1]))),
        "the unmatched fraction stays actionable: {committed}"
    );

    // Approved ids and covers read back through the live card contract.
    let (status, cards_body) = cards(&ctx, ctx.issue_ids.clone()).await;
    assert_eq!(status, StatusCode::OK, "{cards_body}");
    let first = card_item(&cards_body, ctx.issue_ids[0]);
    assert_eq!(
        first["comicvine_issue_id"],
        json!(format!("{volume}-issue-1")),
        "{first}"
    );
    assert_eq!(
        first["cover_image_url"],
        json!(format!("https://comicvine.example/{volume}/1.jpg")),
        "{first}"
    );
    let second = card_item(&cards_body, ctx.issue_ids[2]);
    assert_eq!(
        second["comicvine_issue_id"],
        json!(format!("{volume}-issue-2")),
        "{second}"
    );
    assert!(
        second["cover_image_url"].is_null(),
        "missing artwork is reported, never invented: {second}"
    );
    let half = card_item(&cards_body, ctx.issue_ids[1]);
    assert!(
        half["comicvine_issue_id"].is_null(),
        "the unmapped fraction claims no provider identity: {half}"
    );

    // Order, reading state and the single receipt survive the partial commit.
    let (positions, statuses, receipts) = {
        let connection = ctx.state.pool.get().await.unwrap();
        let row = connection
            .query_one(
                "SELECT array_agg(position ORDER BY position),
                        array_agg(status ORDER BY position)
                 FROM issues WHERE thread_id = $1",
                &[&ctx.thread_id],
            )
            .await
            .unwrap();
        let positions: Vec<i32> = row.get(0);
        let statuses: Vec<String> = row.get(1);
        let receipts: i64 = connection
            .query_one("SELECT count(*) FROM catalog_commit_receipts", &[])
            .await
            .unwrap()
            .get(0);
        (positions, statuses, receipts)
    };
    assert_eq!(positions, vec![1, 2, 3], "issue order is untouched");
    assert!(
        statuses.iter().all(|status| status == "unread"),
        "reading state is untouched: {statuses:?}"
    );
    assert_eq!(receipts, 1, "one receipt for the partial commit");

    // #5434 A31: replaying the identical key and payload writes nothing new.
    let (status, replay) = commit(&ctx, &preview_token, "a25-unmatched", approved).await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(
        replay, committed,
        "identical replay returns the same receipt"
    );
    let receipts_after: i64 = {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .query_one("SELECT count(*) FROM catalog_commit_receipts", &[])
            .await
            .unwrap()
            .get(0)
    };
    assert_eq!(receipts_after, 1, "replay creates no duplicate receipt");
    test_support::clear_test_volume_roster(volume);
}

/// #5434 A26-A27: normative 99-regular-issue-plus-#1/2 cardinality.
/// Seed a thread with regular issues #1-#99 plus #1/2 against a roster with
/// 99 unique matching provider ids and no half issue, then assert
/// safe_exact_match == 99, unmatched_owned_rows == [half_issue_id], can_commit,
/// and 99 persisted mappings with covers.
#[tokio::test]
async fn normative_ninety_nine_plus_half_commits_all_regular_issues() {
    // Build issue numbers: #1 through #99, plus #1/2 at position 100.
    let mut numbers: Vec<String> = (1..=99).map(|n| n.to_string()).collect();
    numbers.push("1/2".to_string());
    let numbers_ref: Vec<&str> = numbers.iter().map(|s| s.as_str()).collect();

    let ctx = setup("frac-normative", "X-Men", &numbers_ref).await;
    let volume = "4050-5434-xmen-normative";

    // Roster: 99 unique provider issues for #1-#99, all with covers.
    // No provider issue for #1/2.
    let mut roster = Vec::with_capacity(99);
    for i in 1..=99 {
        roster.push(roster_entry(volume, &i.to_string(), 700_000 + i, true));
    }

    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "X-Men", 99),
        roster,
    );

    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(body["counts"]["safe_exact_match"], json!(99), "{body}");
    assert_eq!(body["counts"]["unresolved"], json!(1), "{body}");
    eprintln!("can_commit = {:?}", body["can_commit"]);
    eprintln!("full body = {body}");

    // The half issue is the only unmatched owned row.
    let half_issue_id = ctx.issue_ids[99]; // #1/2 is at index 99 (0-based)
    let half_row = body["rows"]
        .as_array()
        .expect("preview rows")
        .iter()
        .find(|row| row["issue_id"] == json!(half_issue_id))
        .expect("fractional row");
    assert_eq!(half_row["classification"], "unresolved", "{half_row}");
    assert_eq!(half_row["default_selected"], json!(false), "{half_row}");
    assert_eq!(half_row["proposed_mapping"], json!(false), "{half_row}");

    // Can commit with the 99 safe rows.
    let preview_token = body["preview_token"].as_str().expect("token").to_string();
    let approved = default_selected_row_ids(&body);
    assert_eq!(approved.len(), 99, "{body}");
    assert!(body["can_commit"].as_bool().unwrap_or(false), "can_commit must be true");

    let (status, committed) = commit(&ctx, &preview_token, "a26-a27-normative", approved.clone()).await;
    assert_eq!(status, StatusCode::OK, "{committed}");

    // 99 persisted mappings.
    let mut expected = Vec::new();
    for i in 0..99 {
        expected.push(ctx.issue_ids[i]);
    }
    expected.sort_unstable();
    assert_eq!(confirmed_ids(&committed), expected, "{committed}");

    // The half issue stays actionable.
    let needs_review: Vec<i64> = committed["needs_review_issue_ids"]
        .as_array()
        .expect("needs review ids")
        .iter()
        .map(|value| value.as_i64().expect("issue id"))
        .collect();
    assert!(
        needs_review.contains(&(i64::from(half_issue_id))),
        "the unmatched fraction stays actionable: {committed}"
    );

    // All 99 approved issues have exact external IDs and covers read back.
    let (status, cards_body) = cards(&ctx, ctx.issue_ids[0..99].to_vec()).await;
    assert_eq!(status, StatusCode::OK, "{cards_body}");
    for i in 0..99 {
        let item = card_item(&cards_body, ctx.issue_ids[i]);
        assert_eq!(
            item["comicvine_issue_id"],
            json!(format!("{volume}-issue-{}", i + 1)),
            "issue {}: {item}",
            i + 1
        );
        assert_eq!(
            item["cover_image_url"],
            json!(format!("https://comicvine.example/{volume}/{}.jpg", i + 1)),
            "issue {}: {item}",
            i + 1
        );
    }

    // The half issue claims no provider identity.
    let (status, half_cards) = cards(&ctx, vec![half_issue_id]).await;
    assert_eq!(status, StatusCode::OK, "{half_cards}");
    let half = card_item(&half_cards, half_issue_id);
    assert!(
        half["comicvine_issue_id"].is_null(),
        "the unmapped fraction claims no provider identity: {half}"
    );

    // Order, reading state and the single receipt survive the partial commit.
    let (positions, statuses, receipts) = {
        let connection = ctx.state.pool.get().await.unwrap();
        let row = connection
            .query_one(
                "SELECT array_agg(position ORDER BY position),
                        array_agg(status ORDER BY position)
                 FROM issues WHERE thread_id = $1",
                &[&ctx.thread_id],
            )
            .await
            .unwrap();
        let positions: Vec<i32> = row.get(0);
        let statuses: Vec<String> = row.get(1);
        let receipts: i64 = connection
            .query_one("SELECT count(*) FROM catalog_commit_receipts", &[])
            .await
            .unwrap()
            .get(0);
        (positions, statuses, receipts)
    };
    assert_eq!(positions.len(), 100, "all 100 issues present");
    assert_eq!(positions[0], 1, "issue order starts at 1");
    assert_eq!(positions[99], 100, "issue order ends at 100");
    assert!(
        statuses.iter().all(|status| status == "unread"),
        "reading state is untouched: {statuses:?}"
    );
    assert_eq!(receipts, 1, "one receipt for the partial commit");

    // #5434 A31: replaying the identical key and payload writes nothing new.
    let (status, replay) = commit(&ctx, &preview_token, "a26-a27-normative", approved).await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(
        replay, committed,
        "identical replay returns the same receipt"
    );
    let receipts_after: i64 = {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .query_one("SELECT count(*) FROM catalog_commit_receipts", &[])
            .await
            .unwrap()
            .get(0)
    };
    assert_eq!(receipts_after, 1, "replay creates no duplicate receipt");

    // Verify 99 confirmed mappings in DB, none for the half issue.
    let confirmed_count: i64 = {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings
                 WHERE issue_id = ANY($1) AND status = 'confirmed'",
                &[&ctx.issue_ids],
            )
            .await
            .unwrap()
            .get(0)
    };
    assert_eq!(confirmed_count, 99, "exactly 99 confirmed mappings");

    let half_mappings: i64 = {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings
                 WHERE issue_id = $1 AND status = 'confirmed'",
                &[&half_issue_id],
            )
            .await
            .unwrap()
            .get(0)
    };
    assert_eq!(half_mappings, 0, "half issue has no confirmed mapping");

    test_support::clear_test_volume_roster(volume);
}

/// #5434 A46: a repeat adds rows without erasing earlier confirmed success.
#[tokio::test]
async fn repeating_partial_commits_never_erase_earlier_success() {
    let ctx = setup("frac-repeat", "Half Repeat", &["1", "1/2", "2"]).await;
    let volume = "4050-5434-half-repeat";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "Half Repeat", 2),
        vec![
            roster_entry(volume, "1", 606_001, true),
            roster_entry(volume, "2", 606_002, true),
        ],
    );

    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let preview_token = body["preview_token"].as_str().expect("token").to_string();
    let first_row = safe_row_for(&body, ctx.issue_ids[0]);

    let (status, first_commit) = commit(&ctx, &preview_token, "a46-first", vec![first_row]).await;
    assert_eq!(status, StatusCode::OK, "{first_commit}");
    assert_eq!(
        confirmed_ids(&first_commit),
        vec![ctx.issue_ids[0]],
        "{first_commit}"
    );

    // A repeat is a new reader operation: fresh preview, remaining row only.
    // The earlier success is not re-approved, not rewritten, not erased.
    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let preview_token = body["preview_token"].as_str().expect("token").to_string();
    let second_row = safe_row_for(&body, ctx.issue_ids[2]);
    let (status, second_commit) =
        commit(&ctx, &preview_token, "a46-second", vec![second_row]).await;
    assert_eq!(status, StatusCode::OK, "{second_commit}");
    assert_eq!(
        confirmed_ids(&second_commit),
        vec![ctx.issue_ids[2]],
        "{second_commit}"
    );
    let already: Vec<i64> = second_commit["already_confirmed_issue_ids"]
        .as_array()
        .expect("already confirmed ids")
        .iter()
        .map(|value| value.as_i64().expect("issue id"))
        .collect();
    assert!(
        already.contains(&(i64::from(ctx.issue_ids[0]))),
        "the first commit's success survives the repeat: {second_commit}"
    );

    let (external_id, mappings) = {
        let connection = ctx.state.pool.get().await.unwrap();
        let external_id: String = connection
            .query_one(
                "SELECT e.external_id
                 FROM issue_external_identity_mappings m
                 JOIN external_identities e ON e.id = m.external_identity_id
                 WHERE m.issue_id = $1 AND m.status = 'confirmed'",
                &[&ctx.issue_ids[0]],
            )
            .await
            .unwrap()
            .get(0);
        let mappings: i64 = connection
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings
                 WHERE issue_id = $1 AND status = 'confirmed'",
                &[&ctx.issue_ids[0]],
            )
            .await
            .unwrap()
            .get(0);
        (external_id, mappings)
    };
    assert_eq!(
        external_id,
        format!("{volume}-issue-1"),
        "the earlier confirmed identity is unchanged"
    );
    assert_eq!(mappings, 1, "the repeat never duplicates the mapping");
    test_support::clear_test_volume_roster(volume);
}
