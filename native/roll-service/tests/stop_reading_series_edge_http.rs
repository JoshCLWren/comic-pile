#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Edge-case HTTP regressions for stop-reading-series (#6744): ambiguous
//! volume identity, cycle rollback, and oversized volume identity.

#[path = "stop_reading_series/support.rs"]
#[allow(dead_code)]
mod support;
use axum::http::StatusCode;
use serde_json::json;
use support::*;

#[tokio::test(flavor = "multi_thread")]
async fn ambiguous_and_unmapped_threads_are_handled_safely() {
    let ctx = setup(
        "stopambig",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let user = ctx.user_id;
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES \
             (6746101,'comicvine','series','4050-3001','{{}}'::json,NOW(),NOW()),\
             (6746102,'comicvine','series','4050-3002','{{}}'::json,NOW(),NOW());\
             INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at, total_issues) VALUES \
             (674601,{user},'Ambiguous Man',2,1,'active',NOW(),2),\
             (674602,{user},'Unmapped Man',2,2,'active',NOW(),2);\
             INSERT INTO thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at) VALUES \
             (6746201,674601,6746101,'confirmed','fixture',NOW(),NOW()),\
             (6746202,674601,6746102,'confirmed','fixture',NOW(),NOW());\
             INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES \
             (6746301,674601,'1','unread',1,NOW()),(6746302,674601,'2','unread',2,NOW()),\
             (6746401,674602,'1','unread',1,NOW()),(6746402,674602,'2','unread',2,NOW());"
        ),
    )
    .await;

    // Auto with two confirmed volumes refuses and changes nothing.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": 674601})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    assert!(
        body["detail"]
            .as_str()
            .unwrap()
            .contains("multiple confirmed volumes"),
        "{body:?}"
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!("SELECT count(*)::text FROM collection_exclusions WHERE user_id = {user}")
        )
        .await,
        vec!["0".to_string()]
    );
    assert_eq!(
        texts(&ctx.state, "SELECT status FROM threads WHERE id = 674601").await,
        vec!["active".to_string()]
    );

    // A caller-supplied volume that matches only one of several is refused.
    let (status, _) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": 674601, "comicvine_volume_id": "3001"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Explicit thread scope is exact and safe.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": 674601, "scope": "thread"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["scope"], "thread");
    assert!(body["provider"].is_null() && body["external_volume_id"].is_null());
    assert_eq!(ids(&body, "abandoned_issue_ids"), vec![6746301, 6746302]);

    // Unmapped thread falls back to the exact thread scope in auto mode.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": 674602})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["scope"], "thread");
    assert_eq!(
        texts(&ctx.state, &format!("SELECT thread_id::text FROM collection_exclusions WHERE user_id = {user} AND thread_id IS NOT NULL ORDER BY thread_id")).await,
        vec!["674601".to_string(), "674602".to_string()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_rolls_back_when_bypass_would_create_a_cycle() {
    let ctx = setup(
        "stopcycle",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let user = ctx.user_id;
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES \
             (6747101,'comicvine','series','4050-4001','{{}}'::json,NOW(),NOW()),\
             (6747102,'comicvine','series','4050-4002','{{}}'::json,NOW(),NOW()),\
             (6747103,'comicvine','series','4050-4003','{{}}'::json,NOW(),NOW());\
             INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at, total_issues) VALUES \
             (674701,{user},'Cycle X',1,1,'active',NOW(),1),\
             (674702,{user},'Cycle Y',1,2,'active',NOW(),1),\
             (674703,{user},'Cycle Dropped',1,3,'active',NOW(),1);\
             INSERT INTO thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at) VALUES \
             (6747201,674701,6747101,'confirmed','fixture',NOW(),NOW()),\
             (6747202,674702,6747102,'confirmed','fixture',NOW(),NOW()),\
             (6747203,674703,6747103,'confirmed','fixture',NOW(),NOW());\
             INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES \
             (6747301,674701,'1','unread',1,NOW()),\
             (6747401,674702,'1','unread',1,NOW()),\
             (6747501,674703,'1','unread',1,NOW());\
             INSERT INTO dependencies (id, source_issue_id, target_issue_id, origin, classification, provenance, created_at) VALUES \
             (6747601,6747301,6747501,'reader','A','fixture',NOW()),\
             (6747602,6747501,6747401,'reader','A','fixture',NOW()),\
             (6747603,6747401,6747301,'reader','A','fixture',NOW());"
        ),
    )
    .await;

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": 674703})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    assert!(
        body["detail"].as_str().unwrap().contains("cycle"),
        "{body:?}"
    );
    // Nothing was written: no exclusion row, dropped thread still active.
    assert_eq!(
        texts(
            &ctx.state,
            &format!("SELECT count(*)::text FROM collection_exclusions WHERE user_id = {user}")
        )
        .await,
        vec!["0".to_string()]
    );
    assert_eq!(
        texts(&ctx.state, "SELECT status FROM threads WHERE id = 674703").await,
        vec!["active".to_string()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_comicvine_volume_id_is_a_client_error_not_a_database_error() {
    let ctx = setup(
        "stoplongvol",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let user = ctx.user_id;

    // external_volume_id is varchar(100): a longer supplied identity is
    // rejected with 400 before any transaction, never a database 500.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": BP, "comicvine_volume_id": "9".repeat(101)})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    assert!(
        body["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("too long"),
        "{body:?}"
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!("SELECT count(*)::text FROM collection_exclusions WHERE user_id = {user}")
        )
        .await,
        vec!["0".to_string()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn mixed_completed_and_active_restore_lands_active_series_at_front() {
    let ctx = setup(
        "restoremixed",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let user = ctx.user_id;
    // The completed-bound excluded row has the lowest id; the active-bound
    // excluded row must still take queue position 1 (#7726).
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at) VALUES \
             (774701,{user},'Excluded finished',0,0,'excluded',NOW()),\
             (774702,{user},'Excluded active',2,0,'excluded',NOW()),\
             (774703,{user},'First active',3,1,'active',NOW()),\
             (774704,{user},'Second active',3,2,'active',NOW());"
        ),
    )
    .await;

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions/restore",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_ids": [774701, 774702]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(ids(&body, "restored_thread_ids"), vec![774701, 774702]);

    let excluded = texts(
        &ctx.state,
        &format!(
            "SELECT id::text || ':' || status || ':' || queue_position::text FROM threads \
             WHERE user_id = {user} AND id IN (774701, 774702) ORDER BY id"
        ),
    )
    .await;
    assert_eq!(
        excluded,
        vec![
            "774701:completed:0".to_string(),
            "774702:active:1".to_string()
        ]
    );
    let order = texts(
        &ctx.state,
        &format!(
            "SELECT id::text || ':' || queue_position::text FROM threads \
             WHERE user_id = {user} AND status = 'active' ORDER BY queue_position, id"
        ),
    )
    .await;
    assert_eq!(
        order,
        vec!["774702:1", "774703:2", "774704:3"],
        "active restored series takes position 1 and shifts the former #1 down"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn queue_restore_clears_stop_reading_collection_exclusion() {
    let ctx = setup(
        "qrestorestopped",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let user = ctx.user_id;
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, queue_position, status, created_at) VALUES \
             (774801,{user},'East of West',1,1,1,'active',NOW()),\
             (774802,{user},'Paper Girls',1,1,2,'active',NOW());\
             INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES \
             (774811,774801,'1','unread',1,NOW()),\
             (774812,774802,'1','unread',1,NOW());"
        ),
    )
    .await;

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": 774802})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions/restore",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_ids": [774802]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(ids(&body, "restored_thread_ids"), vec![774802]);

    let thread = texts(
        &ctx.state,
        &format!(
            "SELECT id::text || ':' || status || ':' || queue_position::text || ':' || issues_remaining::text \
             FROM threads WHERE id = 774802"
        ),
    )
    .await;
    assert_eq!(
        thread,
        vec!["774802:active:1:1".to_string()],
        "queue restore must clear the stop-reading exclusion so the series returns active at the front with its unread issue intact"
    );

    let exclusions = texts(
        &ctx.state,
        &format!("SELECT count(*)::text FROM collection_exclusions WHERE user_id = {user}"),
    )
    .await;
    assert_eq!(exclusions, vec!["0".to_string()]);

    let order = texts(
        &ctx.state,
        &format!(
            "SELECT id::text || ':' || queue_position::text FROM threads \
             WHERE user_id = {user} AND status = 'active' ORDER BY queue_position, id"
        ),
    )
    .await;
    assert_eq!(order, vec!["774802:1", "774801:2"]);
}
