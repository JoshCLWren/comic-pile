//! #7597 regression: `queue_exclusion_groups.reading_list_id` is a real FK
//! (`ON DELETE SET NULL`) replacing the polymorphic `source_id`. Deleting the
//! reading list nulls the link but keeps the group (kind and name) restorable,
//! and plan/crossover groups keep kind and name with a null link from the start.

use super::*;

async fn group_row(ctx: &Ctx, group_id: i32) -> (String, Option<i32>, String) {
    let row = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT source_kind, reading_list_id, source_name \
             FROM queue_exclusion_groups WHERE id = $1 AND user_id = $2",
            &[&group_id, &ctx.user_id],
        )
        .await
        .unwrap();
    (row.get(0), row.get(1), row.get(2))
}

async fn bulk_exclude(ctx: &Ctx, thread_id: i32, kind: &str, id: i32, name: &str) -> Value {
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "thread_ids": [thread_id],
                "source": { "kind": kind, "id": id, "name": name }
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["group"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_the_reading_list_nulls_the_group_link_but_keeps_it_restorable() {
    let ctx = setup("qex7597").await;
    let t1 = insert_thread(&ctx, "Alpha", 1, "active").await;
    let list_id: i32 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at) \
             VALUES ($1, 'Doomed List', 'loose', NOW(), NOW()) RETURNING id",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);

    let group = bulk_exclude(&ctx, t1, "reading_list", list_id, "Doomed List").await;
    let group_id = group["id"].as_i64().expect("group id") as i32;
    assert_eq!(group["source_id"].as_i64(), Some(i64::from(list_id)));
    assert_eq!(
        group_row(&ctx, group_id).await,
        ("reading_list".to_string(), Some(list_id), "Doomed List".to_string())
    );

    // Deleting the list nulls the link (FK SET NULL); kind and name survive.
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute("DELETE FROM custom_cbl_lists WHERE id = $1", &[&list_id])
        .await
        .unwrap();
    assert_eq!(
        group_row(&ctx, group_id).await,
        ("reading_list".to_string(), None, "Doomed List".to_string())
    );

    // The excluded listing reports a null source id with kind and name intact.
    let (status, body) = send(
        &ctx.state,
        authed("GET", "/api/v2/threads?collection=excluded", &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let threads = body["threads"].as_array().unwrap();
    assert_eq!(threads.len(), 1, "{body:?}");
    let listed = &threads[0]["queue_exclusion_group"];
    assert_eq!(listed["id"].as_i64(), Some(i64::from(group_id)));
    assert!(listed["source_id"].is_null(), "{body:?}");
    assert_eq!(listed["source_kind"], "reading_list");
    assert_eq!(listed["source_name"], "Doomed List");

    // The group is still restorable after its list is gone.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            &format!("/api/v2/queue-exclusion-groups/{group_id}/restore"),
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["restored_thread_ids"], json!([t1]));
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_and_crossover_groups_keep_kind_and_name_with_a_null_link() {
    let ctx = setup("qex7597pc").await;
    for (position, kind, source_id, name) in [
        (1, "reading_plan", 7, "Plan P"),
        (2, "crossover", 3, "Crossover X"),
    ] {
        let thread_id = insert_thread(&ctx, name, position, "active").await;
        let group = bulk_exclude(&ctx, thread_id, kind, source_id, name).await;
        let group_id = group["id"].as_i64().expect("group id") as i32;
        assert!(group["source_id"].is_null(), "{group:?}");
        assert_eq!(group["source_kind"], kind);
        assert_eq!(group["source_name"], name);
        assert_eq!(
            group_row(&ctx, group_id).await,
            (kind.to_string(), None, name.to_string())
        );
    }
}
