#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression for the typed abandonment preview (#7652, #7662): one commit
//! writes exactly the typed rows for the computed scope, the typed rows must
//! rebuild the scope document exactly, and an idempotent replay must not
//! duplicate them.

mod reading_abandonment_support;

use axum::http::StatusCode;
use reading_abandonment_support::*;
use serde_json::{json, Value};

async fn setup(prefix: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    setup_with_url(prefix, url).await
}

async fn request(
    ctx: &Ctx,
    method: &str,
    path: &str,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    send(
        &ctx.state,
        authed(method, path, &ctx.token, &ctx.csrf, payload),
    )
    .await
}

/// Rebuild the scope document from the typed tables only. `mode`,
/// `anchor_issue_id` and `scope_hash` come from the operation row; every other
/// field is the persisted typed rows.
const TYPED_PREVIEW_SQL: &str = r#"
SELECT jsonb_build_object(
    'mode', o.mode,
    'anchor_issue_id', o.anchor_issue_id,
    'scope_hash', o.scope_hash,
    'series', coalesce((
        SELECT jsonb_agg(jsonb_build_object(
            'thread_id', s.thread_id,
            'series_title', s.series_title,
            'scope', s.scope,
            'issue_ids', coalesce((
                SELECT jsonb_agg(i.issue_id ORDER BY i.position)
                FROM public.reading_abandonment_preview_series_issues AS i
                WHERE i.operation_id = s.operation_id
                  AND i.series_position = s.position AND i.kind = 'issue'
            ), '[]'::jsonb),
            'excluded_issue_ids', coalesce((
                SELECT jsonb_agg(i.issue_id ORDER BY i.position)
                FROM public.reading_abandonment_preview_series_issues AS i
                WHERE i.operation_id = s.operation_id
                  AND i.series_position = s.position AND i.kind = 'excluded'
            ), '[]'::jsonb),
            'protected_issue_ids', coalesce((
                SELECT jsonb_agg(i.issue_id ORDER BY i.position)
                FROM public.reading_abandonment_preview_series_issues AS i
                WHERE i.operation_id = s.operation_id
                  AND i.series_position = s.position AND i.kind = 'protected'
            ), '[]'::jsonb),
            'off_list_issue_count', s.off_list_issue_count,
            'list_entry_ids', coalesce((
                SELECT jsonb_agg(e.entry_id ORDER BY e.position)
                FROM public.reading_abandonment_preview_series_entries AS e
                WHERE e.operation_id = s.operation_id
                  AND e.series_position = s.position
            ), '[]'::jsonb),
            'shared_commitments', coalesce((
                SELECT jsonb_agg(jsonb_build_object(
                    'kind', c.kind, 'id', c.list_id,
                    'name', c.name, 'issue_count', c.issue_count
                ) ORDER BY c.position)
                FROM public.reading_abandonment_preview_series_commitments AS c
                WHERE c.operation_id = s.operation_id
                  AND c.series_position = s.position
            ), '[]'::jsonb),
            'protected', s.protected
        ) ORDER BY s.position)
        FROM public.reading_abandonment_preview_series AS s
        WHERE s.operation_id = o.id
    ), '[]'::jsonb),
    'affected_lists', coalesce((
        SELECT jsonb_agg(jsonb_build_object(
            'id', a.list_id, 'name', a.name,
            'is_source', a.is_source, 'shared_issue_count', a.shared_issue_count
        ) ORDER BY a.position)
        FROM public.reading_abandonment_preview_affected_lists AS a
        WHERE a.operation_id = o.id
    ), '[]'::jsonb),
    'shared_commitments', coalesce((
        SELECT jsonb_agg(jsonb_build_object(
            'kind', c.kind, 'id', c.list_id,
            'name', c.name, 'issue_count', c.issue_count
        ) ORDER BY c.position)
        FROM public.reading_abandonment_preview_commitments AS c
        WHERE c.operation_id = o.id
    ), '[]'::jsonb),
    'reachable_issue_ids', coalesce((
        SELECT jsonb_agg(r.issue_id ORDER BY r.position)
        FROM public.reading_abandonment_preview_reachable_issues AS r
        WHERE r.operation_id = o.id
    ), '[]'::jsonb),
    'discards_unstarted_adoption', p.discards_unstarted_adoption,
    'discard_generation', CASE
        WHEN p.discard_adoption_id IS NULL THEN 'null'::jsonb
        ELSE jsonb_build_object(
            'source_list_id', p.discard_source_list_id,
            'list_id', p.discard_list_id,
            'adoption_id', p.discard_adoption_id)
    END
)
FROM public.reading_abandonment_operations AS o
JOIN public.reading_abandonment_previews AS p ON p.operation_id = o.id
WHERE o.id = $1
"#;

/// The scope document in the shape the typed tables persist, built from the
/// preview response. API-only summary fields are omitted; `discard_generation`
/// is not exposed by the preview response and is null for this non-discard
/// scope.
fn scope_document(preview: &Value) -> Value {
    let series = preview["series"]
        .as_array()
        .expect("preview series")
        .iter()
        .map(|series| {
            json!({
                "thread_id": series["thread_id"],
                "series_title": series["series_title"],
                "scope": series["scope"],
                "issue_ids": series["issue_ids"],
                "excluded_issue_ids": series["excluded_issue_ids"],
                "protected_issue_ids": series["protected_issue_ids"],
                "off_list_issue_count": series["off_list_issue_count"],
                "list_entry_ids": series["list_entry_ids"],
                "shared_commitments": series["shared_commitments"],
                "protected": series["protected"],
            })
        })
        .collect::<Vec<_>>();
    json!({
        "mode": preview["mode"],
        "anchor_issue_id": preview["anchor_issue_id"],
        "scope_hash": preview["scope_hash"],
        "series": series,
        "affected_lists": preview["affected_personal_lists"],
        "shared_commitments": preview["shared_commitments"],
        "reachable_issue_ids": preview["reachable_issue_ids"],
        "discards_unstarted_adoption": preview["discards_unstarted_adoption"],
        "discard_generation": Value::Null,
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn commit_writes_typed_preview_rows_and_a_replay_does_not_duplicate_them() {
    let ctx = setup("abandon-preview-typed").await;
    let series = insert_thread(&ctx, ctx.user_id, "Typed series", "active", 1).await;
    let other_series = insert_thread(&ctx, ctx.user_id, "Other series", "active", 2).await;
    let whole_series = insert_thread(&ctx, ctx.user_id, "Whole series", "active", 3).await;
    let first = insert_issue(&ctx, series, 1, "unread").await;
    let second = insert_issue(&ctx, series, 2, "unread").await;
    let downstream = insert_issue(&ctx, other_series, 1, "unread").await;
    let whole_issue = insert_issue(&ctx, whole_series, 1, "unread").await;
    let list = insert_list(&ctx, ctx.user_id, "Typed list", "strict").await;
    insert_entry(&ctx, list, first, 1, false, "none").await;
    insert_entry(&ctx, list, second, 2, false, "none").await;
    insert_entry(&ctx, list, whole_issue, 3, false, "none").await;
    let shared = insert_list(&ctx, ctx.user_id, "Shared list", "loose").await;
    insert_entry(&ctx, shared, first, 1, false, "none").await;
    insert_prerequisite(&ctx, first, downstream).await;

    let preview_path = format!("/api/v2/reading-lists/{list}/abandonment-previews");
    let commit_path = format!("/api/v2/reading-lists/{list}/abandonments");
    let (status, preview) = request(
        &ctx,
        "POST",
        &preview_path,
        Some(json!({"mode": "whole_list"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    let scope_hash = preview["scope_hash"].clone();
    let payload = json!({
        "mode": "whole_list",
        "expected_scope_hash": scope_hash,
    });
    let (status, committed) = request(&ctx, "POST", &commit_path, Some(payload.clone())).await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    let operation_id = committed["id"].as_i64().unwrap() as i32;

    let conn = ctx.state.pool.get().await.unwrap();
    let rebuilt: Value = conn
        .query_one(TYPED_PREVIEW_SQL, &[&operation_id])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        rebuilt,
        scope_document(&preview),
        "the typed rows must reproduce the preview document exactly"
    );
    drop(conn);

    // Every child surface of this scope is populated.
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_preview_series WHERE operation_id = $1",
            &[&operation_id]
        )
        .await,
        2
    );
    assert!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_preview_series_issues \
             WHERE operation_id = $1",
            &[&operation_id]
        )
        .await
            > 0
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_preview_commitments \
             WHERE operation_id = $1",
            &[&operation_id]
        )
        .await,
        1
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_preview_affected_lists \
             WHERE operation_id = $1",
            &[&operation_id]
        )
        .await,
        2
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_preview_reachable_issues \
             WHERE operation_id = $1",
            &[&operation_id]
        )
        .await,
        1
    );

    // An idempotent replay returns the durable operation and writes nothing.
    let before = scalar_i64(
        &ctx,
        "SELECT count(*) FROM reading_abandonment_preview_series_issues",
        &[],
    )
    .await;
    let (status, replayed) = request(&ctx, "POST", &commit_path, Some(payload)).await;
    assert_eq!(status, StatusCode::OK, "{replayed}");
    assert_eq!(replayed["id"], committed["id"]);
    assert_eq!(replayed["idempotent"], true);
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_preview_series_issues",
            &[]
        )
        .await,
        before,
        "a replay must not duplicate the typed rows"
    );
}
