#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #5962: persistent reader-owned Roll include/exclude tag constraints through
//! the mounted router and the canonical Reading List eligibility inputs.

use comicpile_roll_service::test_support;

/// The shared fixture provisions the canonical schema through this harness,
/// so this file remains a DB-backed HTTP test for the route guard.
#[allow(dead_code)]
fn db_harness_marker() -> impl std::future::Future<Output = String> {
    test_support::database_url()
}

#[path = "support/roll_tag_filters.rs"]
mod roll_tag_filter_support;

use axum::http::StatusCode;
use roll_tag_filter_support::{add_reader, patch_filters_from, reader_with_series, thread_ids};
use serde_json::json;

#[tokio::test]
async fn absent_setting_is_neutral_and_leaves_the_pool_unchanged() {
    let (reader, series) = reader_with_series(3).await;
    let (status, body) = reader.send("GET", "/api/v2/roll/tagFilters", None).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active"], false);
    assert_eq!(body["include_mode"], "any");
    assert_eq!(body["include_tags"], json!([]));
    assert_eq!(body["exclude_tags"], json!([]));
    let eligible = reader.eligible().await;
    assert_eq!(
        thread_ids(&eligible),
        series.iter().map(|(thread, _)| *thread).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn any_inclusion_keeps_candidates_with_one_of_the_tags() {
    let (reader, series) = reader_with_series(3).await;
    let first = reader.create_tag("Filter One").await;
    let second = reader.create_tag("Filter Two").await;
    reader.assign(first, "Thread", series[0].0).await;
    reader.assign(second, "Thread", series[1].0).await;

    let (status, body) = reader
        .patch_filters(json!({
            "include_mode": "any",
            "include_tag_ids": [first, second],
            "exclude_tag_ids": []
        }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active"], true);
    assert_eq!(body["include_mode"], "any");
    assert_eq!(
        thread_ids(&reader.eligible().await),
        vec![series[0].0, series[1].0]
    );
}

#[tokio::test]
async fn all_inclusion_requires_every_tag_and_reports_all_filtered() {
    let (reader, series) = reader_with_series(3).await;
    let first = reader.create_tag("All One").await;
    let second = reader.create_tag("All Two").await;
    reader.assign(first, "Thread", series[0].0).await;
    reader.assign(second, "Thread", series[0].0).await;
    reader.assign(first, "Thread", series[1].0).await;

    let (status, body) = reader
        .patch_filters(json!({
            "include_mode": "all",
            "include_tag_ids": [first, second],
            "exclude_tag_ids": []
        }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(thread_ids(&reader.eligible().await), vec![series[0].0]);

    let (status, body) = reader
        .patch_filters(json!({
            "include_mode": "all",
            "include_tag_ids": [first, second],
            "exclude_tag_ids": [first]
        }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let eligible = reader.eligible().await;
    assert!(thread_ids(&eligible).is_empty());
    assert_eq!(eligible["pool_reason"], "all_filtered");

    // Bootstrap must share the same truthful explanation and no faces.
    reader.initialize_session().await;
    let (status, bootstrap) = reader.send("GET", "/api/v2/roll/bootstrap", None).await;
    assert_eq!(status, StatusCode::OK, "{bootstrap:?}");
    assert_eq!(bootstrap["pool_reason"], "all_filtered");
    assert_eq!(bootstrap["rollable"], json!([]));
}

#[tokio::test]
async fn exclusion_wins_when_both_sides_match() {
    let (reader, series) = reader_with_series(2).await;
    let keep = reader.create_tag("Keep").await;
    let drop = reader.create_tag("Drop").await;
    reader.assign(keep, "Thread", series[0].0).await;
    reader.assign(drop, "Thread", series[0].0).await;
    reader.assign(keep, "Thread", series[1].0).await;

    let (status, body) = reader
        .patch_filters(json!({
            "include_mode": "any",
            "include_tag_ids": [keep],
            "exclude_tag_ids": [drop]
        }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(thread_ids(&reader.eligible().await), vec![series[1].0]);
}

#[tokio::test]
async fn direct_issue_inheritance_reaches_the_candidate_constraint() {
    let (reader, series) = reader_with_series(2).await;
    let direct = reader.create_tag("Direct Issue").await;
    reader.assign(direct, "Issue", series[0].1).await;
    let (status, body) = reader
        .patch_filters(json!({
            "include_mode": "any",
            "include_tag_ids": [direct],
            "exclude_tag_ids": []
        }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(thread_ids(&reader.eligible().await), vec![series[0].0]);
}

#[tokio::test]
async fn continuity_plan_inheritance_reaches_plan_members() {
    let (reader, series) = reader_with_series(2).await;
    let tag = reader.create_tag("Plan Tag").await;
    let client = reader.state.pool.get().await.unwrap();
    let plan_id: i32 = client
        .query_one(
            "INSERT INTO continuity_plans
                (user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
             VALUES ($1, 'Plan', 'informational', '{}'::json, '{}'::json, NOW(), NOW())
             RETURNING id",
            &[&reader.user_id],
        )
        .await
        .unwrap()
        .get(0);
    client
        .execute(
            "INSERT INTO reading_plan_issues
                (plan_id, occurrence_id, issue_id, lane_id, display_position)
             VALUES ($1, 'occurrence-1', $2, 'main', 1)",
            &[&plan_id, &series[1].1],
        )
        .await
        .unwrap();
    drop(client);
    reader.assign(tag, "ContinuityPlan", plan_id).await;

    let (status, body) = reader
        .patch_filters(json!({
            "include_mode": "any",
            "include_tag_ids": [tag],
            "exclude_tag_ids": []
        }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(thread_ids(&reader.eligible().await), vec![series[1].0]);
}

#[tokio::test]
async fn filters_are_owner_scoped_and_do_not_leak_across_readers() {
    let (owner, series) = reader_with_series(2).await;
    let tag = owner.create_tag("Owner Only").await;
    owner.assign(tag, "Thread", series[0].0).await;
    assert_eq!(
        owner
            .patch_filters(json!({
                "include_mode": "any",
                "include_tag_ids": [tag],
                "exclude_tag_ids": []
            }))
            .await
            .0,
        StatusCode::OK
    );

    // A second reader on the same database sees the neutral state and the
    // unfiltered pool, and cannot reference the first reader's private tag.
    let (other, other_series) = add_reader(&owner.state, 2).await;
    assert_ne!(owner.user_id, other.user_id);
    let (status, body) = other.send("GET", "/api/v2/roll/tagFilters", None).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active"], false);
    assert_eq!(
        thread_ids(&other.eligible().await),
        other_series
            .iter()
            .map(|(thread, _)| *thread)
            .collect::<Vec<_>>()
    );
    // The owner's private tag is not visible, so it cannot be referenced.
    let (status, _) = other
        .patch_filters(json!({
            "include_mode": "any",
            "include_tag_ids": [tag],
            "exclude_tag_ids": []
        }))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn sibling_owners_write_filters_concurrently_without_cross_talk() {
    let (owner, series) = reader_with_series(2).await;
    let (other, other_series) = add_reader(&owner.state, 2).await;
    let owner_tag = owner.create_tag("Concurrent Owner").await;
    let other_tag = other.create_tag("Concurrent Other").await;
    owner.assign(owner_tag, "Thread", series[0].0).await;
    other.assign(other_tag, "Thread", other_series[0].0).await;

    let (owner_state, owner_token, owner_csrf) = owner.detached_credentials();
    let (other_state, other_token, other_csrf) = other.detached_credentials();
    let (saved_owner, saved_other) = tokio::join!(
        patch_filters_from(
            owner_state,
            owner_token,
            owner_csrf,
            json!({"include_mode": "any", "include_tag_ids": [owner_tag], "exclude_tag_ids": []}),
        ),
        patch_filters_from(
            other_state,
            other_token,
            other_csrf,
            json!({"include_mode": "any", "include_tag_ids": [], "exclude_tag_ids": [other_tag]}),
        ),
    );
    assert_eq!(saved_owner.0, StatusCode::OK, "{saved_owner:?}");
    assert_eq!(saved_other.0, StatusCode::OK, "{saved_other:?}");
    assert_eq!(thread_ids(&owner.eligible().await), vec![series[0].0]);
    assert_eq!(thread_ids(&other.eligible().await), vec![other_series[1].0]);

    // Two concurrent writes by the same reader still converge to one valid
    // setting: the upsert is keyed by owner, so it cannot create a duplicate.
    let (state, token, csrf) = owner.detached_credentials();
    let (include, exclude) = tokio::join!(
        patch_filters_from(
            state.clone(),
            token.clone(),
            csrf.clone(),
            json!({"include_mode": "any", "include_tag_ids": [owner_tag], "exclude_tag_ids": []}),
        ),
        patch_filters_from(
            state,
            token,
            csrf,
            json!({"include_mode": "any", "include_tag_ids": [], "exclude_tag_ids": [owner_tag]}),
        ),
    );
    assert_eq!(include.0, StatusCode::OK, "{include:?}");
    assert_eq!(exclude.0, StatusCode::OK, "{exclude:?}");
    let (status, filters) = owner.send("GET", "/api/v2/roll/tagFilters", None).await;
    assert_eq!(status, StatusCode::OK, "{filters:?}");
    assert_eq!(filters["active"], true);
}

#[tokio::test]
async fn invalid_modes_bounds_duplicates_and_unavailable_tags_are_rejected() {
    let (reader, _series) = reader_with_series(1).await;
    let tag = reader.create_tag("Reject").await;
    for body in [
        json!({"include_mode": "some", "include_tag_ids": [tag], "exclude_tag_ids": []}),
        json!({"include_mode": "any", "include_tag_ids": [tag, tag], "exclude_tag_ids": []}),
        json!({"include_mode": "any", "include_tag_ids": [0], "exclude_tag_ids": []}),
        json!({"include_mode": "any", "include_tag_ids": [tag], "exclude_tag_ids": [i32::MAX]}),
        json!({"include_mode": "any", "include_tag_ids": (1..=101).collect::<Vec<i32>>(), "exclude_tag_ids": []}),
    ] {
        let (status, response) = reader.patch_filters(body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{response:?}");
    }
}
