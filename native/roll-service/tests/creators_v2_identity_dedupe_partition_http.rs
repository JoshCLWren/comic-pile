#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed regressions for #7630: a release-adopted copy linked only
//! through the shared catalog identity is the same comic as a directly mapped
//! copy, and rated/read/unread/upcoming partitions stay disjoint. Split from
//! `creators_v2_identity_dedupe_http.rs` to keep each test binary under the
//! file-size cap. These tests seed only synthetic owned rows; no production
//! data is read or changed. Requires `RUST_ROLL_TEST_DATABASE_URL` and
//! hard-fails without it.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const CREATOR_KEY: &str = "creator:42534";
type Conn = deadpool_postgres::Object;

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

#[path = "creators_v2_identity_dedupe_http/support.rs"]
mod support;

use support::*;

/// #7630: a release-adopted copy can carry only the shared catalog link
/// (`issues.catalog_issue_id` -> `catalog_issues.canonical_external_identity_id`)
/// instead of a direct ComicVine mapping. It is still the same comic as the
/// directly mapped owned copy, so the creator page shows one row: the rating
/// and read state are carried to the canonical issue, which is never listed as
/// both "read, not rated" and "upcoming".
#[tokio::test]
async fn catalog_linked_copy_is_the_same_comic() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-7630-catalog").await;
    let conn = state.pool.get().await.unwrap();

    let shared_thread = thread(&conn, user_id, "Tom Strong").await;
    let shared = identity(&conn, "cv-tom-strong-3").await;
    // The release-adopted copy is older, so it is the surviving canonical row.
    let release = unread_issue(&conn, shared_thread, "3").await;
    let catalog = catalog_issue(&conn, shared).await;
    link_catalog(&conn, release, catalog).await;
    // A series mapping carries the creator credit that puts this thread on the
    // creator's page; it is not a comic identity, so the catalog link above is
    // what groups the two copies.
    let volume = series_identity_with_credits(&conn, "cv-volume-tom-strong").await;
    map_identity(&conn, release, volume).await;
    // The owned copy is the one the reader actually read and rated. It lives
    // in its own thread: a thread holds one issue per issue number.
    let owned_thread = thread(&conn, user_id, "Tom Strong (owned)").await;
    let owned = issue(&conn, owned_thread, "3").await;
    map_identity(&conn, owned, shared).await;
    rate(&conn, user_id, owned_thread, owned, 3.5).await;

    let body = detail(&state, &token, &csrf).await;
    assert_eq!(body["summary"]["ratings_count"], 1, "{body:?}");
    assert_eq!(body["summary"]["read_unrated_count"], 0, "{body:?}");
    assert_eq!(body["summary"]["upcoming_count"], 0, "{body:?}");
    assert_eq!(
        issue_ids(&body, "rated_issues"),
        vec![release as i64],
        "{body:?}"
    );
    assert_eq!(body["rated_issues"][0]["effective_rating"], 3.5, "{body:?}");
    assert_eq!(body["rated_issues"][0]["status"], "read", "{body:?}");
    assert!(
        issue_ids(&body, "read_unrated_issues").is_empty(),
        "{body:?}"
    );
    assert!(issue_ids(&body, "upcoming_issues").is_empty(), "{body:?}");
    assert_eq!(body["coverage"]["rated_issues_total"], 1, "{body:?}");
    assert_eq!(body["coverage"]["read_unrated_issues_total"], 0, "{body:?}");
}

/// #7630: one issue is one row. An unread issue that already carries a rating
/// is listed under Rated with its true unread state, not repeated as Upcoming.
#[tokio::test]
async fn unread_rated_issue_is_listed_once() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-7630-partition").await;
    let conn = state.pool.get().await.unwrap();

    let rated_thread = thread(&conn, user_id, "Supreme").await;
    let rated = unread_issue(&conn, rated_thread, "63").await;
    map_identity(&conn, rated, identity(&conn, "cv-supreme-63").await).await;
    rate(&conn, user_id, rated_thread, rated, 3.5).await;

    let upcoming_thread = thread(&conn, user_id, "Supreme").await;
    let upcoming = unread_issue(&conn, upcoming_thread, "64").await;
    map_identity(&conn, upcoming, identity(&conn, "cv-supreme-64").await).await;

    let body = detail(&state, &token, &csrf).await;
    assert_eq!(
        issue_ids(&body, "rated_issues"),
        vec![rated as i64],
        "{body:?}"
    );
    assert_eq!(body["rated_issues"][0]["status"], "unread", "{body:?}");
    assert_eq!(
        issue_ids(&body, "upcoming_issues"),
        vec![upcoming as i64],
        "{body:?}"
    );
    assert_eq!(body["summary"]["upcoming_count"], 1, "{body:?}");
}
