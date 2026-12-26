#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6292: Roll/Queue eligibility reads align with shared Reading List
//! definitions.
//!
//! The authored sequence (mode, order, gates) comes from the one
//! shared definition and is projected onto each adopter's own issues. Reader
//! state — read markers, ratings, queue position, skips, overlap decisions,
//! exclusions — stays local, and an entry one adopter cannot resolve is a
//! durable pending reference for that adopter alone. It never borrows another
//! reader's issue and never changes another reader's eligibility.

#[allow(dead_code)]
mod global_cbl_common;

use axum::http::StatusCode;
use comicpile_roll_service::{config::Config, test_support, AppState};
use global_cbl_common::*;
use std::sync::Arc;

async fn setup() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn eligible_issue_ids(state: &Arc<AppState>, reader: &Reader) -> Vec<i32> {
    let (status, body) = authed(
        state,
        "GET",
        "/api/v2/roll/eligible-issue-ids",
        reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["issue_ids"]
        .as_array()
        .expect("eligible issue_ids array")
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect()
}

async fn participation_rows(
    state: &Arc<AppState>,
    reader_id: i32,
) -> Vec<(i32, i32, String, bool)> {
    let conn = state.pool.get().await.unwrap();
    conn.query(
        "SELECT e.position, e.issue_id, e.gate, e.skipped \
         FROM custom_cbl_lists l JOIN custom_cbl_entries e ON e.list_id = l.id \
         WHERE l.user_id = $1 ORDER BY e.position, e.id",
        &[&reader_id],
    )
    .await
    .unwrap()
    .iter()
    .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
    .collect()
}

#[tokio::test]
async fn adopters_share_authored_order_but_keep_private_eligibility() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "cbl-elig-authority").await;
    let reader_b = register(&state, "cbl-elig-b").await;
    let reader_c = register(&state, "cbl-elig-c").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;

    let (status, b_adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{b_adopted}");
    let (status, c_adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_c,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{c_adopted}");

    // One canonical definition, two independent participations. B resolves
    // every canonical entry onto its own issues; C resolves only the first and
    // records two durable reader-specific pending references.
    assert_eq!(
        entry_issue_ids(&b_adopted["participation"]),
        vec![7201, 7202, 7203]
    );
    assert_eq!(entry_issue_ids(&c_adopted["participation"]), vec![7301]);
    assert_eq!(
        b_adopted["my_unresolved_references"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        c_adopted["my_unresolved_references"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    for (reader, expected) in [
        (&reader_b, [Some(7201), Some(7202), Some(7203)]),
        (&reader_c, [Some(7301), None, None]),
    ] {
        let (status, detail) = authed(
            &state,
            "GET",
            &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
            reader,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{detail}");
        let mapped = detail["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["my_issue_id"].as_i64())
            .collect::<Vec<_>>();
        assert_eq!(
            mapped, expected,
            "mapping is scoped to the caller's personal list"
        );
    }

    let conn = state.pool.get().await.unwrap();
    let definitions: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definitions WHERE id = $1",
            &[&SOURCE_DEF],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(definitions, 1);
    // The fixture seeds the authority's own adoption; the two new readers add
    // one each, and only one canonical definition exists for all three.
    let adoptions: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_adoptions \
             WHERE definition_id = $1 AND user_id = ANY($2::int[])",
            &[&SOURCE_DEF, &vec![authority.id, reader_b.id, reader_c.id]],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(adoptions, 3);

    // Authored mode/order/gates are identical for every adopter
    // up to the entries each reader can resolve onto its own issues.
    let definition_mode: String = conn
        .query_one(
            "SELECT mode FROM global_cbl_definitions WHERE id = $1",
            &[&SOURCE_DEF],
        )
        .await
        .unwrap()
        .get(0);
    for (reader, expected) in [(&reader_b, vec![7201, 7202, 7203]), (&reader_c, vec![7301])] {
        let mode: String = conn
            .query_one(
                "SELECT l.mode FROM custom_cbl_lists l \
                 JOIN global_cbl_definition_adoptions a ON a.custom_cbl_list_id = l.id \
                 WHERE a.user_id = $1 AND a.definition_id = $2",
                &[&reader.id, &SOURCE_DEF],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(mode, definition_mode);
        let rows = participation_rows(&state, reader.id).await;
        let issues: Vec<i32> = rows.iter().map(|row| row.1).collect();
        assert_eq!(issues, expected);
        assert_eq!(rows[0].2, "none");
        if reader.id == reader_b.id {
            assert_eq!(rows[1].2, "after_previous");
            assert_eq!(rows[0].0, 0);
            assert_eq!(rows[1].0, 1);
        }
    }
    drop(conn);

    // Reader B has already read 7201 in the fixture. Its after_previous gate
    // is satisfied, so B offers 7202. C has no mapping for 7202/7203 and must
    // never borrow B's or the authority's issues: it offers only its own 7301.
    let b_before = eligible_issue_ids(&state, &reader_b).await;
    let c_before = eligible_issue_ids(&state, &reader_c).await;
    assert!(b_before.contains(&7202), "B: {b_before:?}");
    assert!(
        !b_before.contains(&7201),
        "read issue offered: {b_before:?}"
    );
    assert!(c_before.contains(&7301), "C: {c_before:?}");
    for foreign in [7201, 7202, 7203, 7101, 7102, 7103] {
        assert!(
            !c_before.contains(&foreign),
            "C borrowed {foreign}: {c_before:?}"
        );
    }

    // Personal writes for B (list-local skip, exclusion, queue position,
    // rating) must not move C's participation or eligibility.
    let c_rows_before = participation_rows(&state, reader_c.id).await;
    let conn = state.pool.get().await.unwrap();
    let b_list: i32 = conn
        .query_one(
            "SELECT l.id FROM custom_cbl_lists l \
             JOIN global_cbl_definition_adoptions a ON a.custom_cbl_list_id = l.id \
             WHERE a.user_id = $1 AND a.definition_id = $2",
            &[&reader_b.id, &SOURCE_DEF],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "UPDATE custom_cbl_entries SET skipped = TRUE WHERE list_id = $1 AND issue_id = 7202",
        &[&b_list],
    )
    .await
    .unwrap();
    conn.execute(
        "UPDATE threads SET queue_position = 77 WHERE user_id = $1",
        &[&reader_b.id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO collection_exclusions (user_id, provider, external_volume_id, created_at) \
         VALUES ($1, 'comicvine', 'cv-volume-b', NOW())",
        &[&reader_b.id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO custom_cbl_overlap_decisions \
           (id, user_id, list_id, continuing_external_identity_id, \
            waiting_external_identity_id, created_at, updated_at) \
         VALUES (9800, $1, $2, 8100, 8109, NOW(), NOW())",
        &[&reader_b.id, &b_list],
    )
    .await
    .unwrap();
    drop(conn);

    assert_eq!(participation_rows(&state, reader_c.id).await, c_rows_before);
    assert_eq!(eligible_issue_ids(&state, &reader_c).await, c_before);
    // A list-local skip is metadata only (docs/READING_LIST_RUNTIME.md): it
    // stays on B's participation and never hides the issue from Roll.
    let b_rows = participation_rows(&state, reader_b.id).await;
    assert!(
        b_rows.iter().any(|row| row.1 == 7202 && row.3),
        "B skip was not stored: {b_rows:?}"
    );
    let b_after = eligible_issue_ids(&state, &reader_b).await;
    assert_eq!(
        b_after,
        vec![7202],
        "B keeps its frontier after a list-local skip: {b_after:?}"
    );

    // B's overlap decision, queue move, rating and read history stay private.
    let conn = state.pool.get().await.unwrap();
    let overlaps: Vec<i64> = conn
        .query(
            "SELECT count(*) FROM custom_cbl_overlap_decisions WHERE user_id = ANY($1::int[]) \
             GROUP BY user_id ORDER BY user_id",
            &[&vec![reader_b.id, reader_c.id]],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(overlaps, vec![1], "only B has an overlap decision");
    let c_queue: i32 = conn
        .query_one(
            "SELECT queue_position FROM threads WHERE user_id = $1",
            &[&reader_c.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(c_queue, 33);
    let c_rating: Option<f64> = conn
        .query_one(
            "SELECT last_rating FROM threads WHERE user_id = $1",
            &[&reader_c.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(c_rating, None);
    let c_read: i64 = conn
        .query_one(
            "SELECT count(*) FROM issues i JOIN threads t ON t.id = i.thread_id \
             WHERE t.user_id = $1 AND i.status = 'read'",
            &[&reader_c.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(c_read, 0);
}

#[tokio::test]
async fn unresolved_entries_are_reader_scoped_and_never_gate_another_adopter() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "cbl-unresolved-authority").await;
    let reader_b = register(&state, "cbl-unresolved-b").await;
    let reader_c = register(&state, "cbl-unresolved-c").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;
    for reader in [&reader_b, &reader_c] {
        let (status, body) = authed(
            &state,
            "POST",
            &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
            reader,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }

    let b_before = eligible_issue_ids(&state, &reader_b).await;
    let b_rows_before = participation_rows(&state, reader_b.id).await;
    let conn = state.pool.get().await.unwrap();
    let definition_before: String = conn
        .query_one(
            "SELECT updated_at::text FROM global_cbl_definitions WHERE id = $1",
            &[&SOURCE_DEF],
        )
        .await
        .unwrap()
        .get(0);
    // Add another unresolved reference that belongs only to C's participation.
    // It must not change B's authored projection, definition revision, or
    // eligibility; the canonical definition is shared, the pending state is not.
    let c_list: i32 = conn
        .query_one(
            "SELECT l.id FROM custom_cbl_lists l \
             JOIN global_cbl_definition_adoptions a ON a.custom_cbl_list_id = l.id \
             WHERE a.user_id = $1 AND a.definition_id = $2",
            &[&reader_c.id, &SOURCE_DEF],
        )
        .await
        .unwrap()
        .get(0);
    let reference: i32 = conn
        .query_one(
            "INSERT INTO global_cbl_definition_unresolved_references \
               (definition_id, custom_cbl_list_id, \"position\", external_issue_identity_id, \
                series_name, issue_number, created_at) \
             VALUES ($1, $2, 4, NULL, 'Shared Series', '5', NOW()) RETURNING id",
            &[&SOURCE_DEF, &c_list],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "SELECT public.mapping_evidence_sync_unresolved_reference($1, \
           '{\"scope\":\"adopter_participation\",\"reason\":\"synthetic\"}'::jsonb)",
        &[&reference],
    )
    .await
    .unwrap();
    drop(conn);

    assert_eq!(participation_rows(&state, reader_b.id).await, b_rows_before);
    assert_eq!(eligible_issue_ids(&state, &reader_b).await, b_before);
    let conn = state.pool.get().await.unwrap();
    let definition_after: String = conn
        .query_one(
            "SELECT updated_at::text FROM global_cbl_definitions WHERE id = $1",
            &[&SOURCE_DEF],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(definition_after, definition_before);
    let c_pending: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_unresolved_references ur \
             JOIN mapping_evidence me ON me.unresolved_reference_id = ur.id \
             WHERE ur.custom_cbl_list_id = $1 AND me.scope = 'adopter_participation'",
            &[&c_list],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(c_pending, 3);
}
