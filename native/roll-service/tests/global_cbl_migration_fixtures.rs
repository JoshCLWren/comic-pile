#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6289: deterministic DB-backed fixture suite for the V13 shared-definition
//! backfill, retry, and rollback/recovery path.

use comicpile_roll_service::{config::Config, test_support, AppState};
use std::sync::Arc;

async fn setup() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    // Replay immutable V13 with the legacy column and typed-copy trigger still
    // present. The separate #7658 tests exercise the current dropped schema.
    test_support::canonical_schema::pin_before_migration(1_798_344_370);
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

/// Admin connection used only to re-run the idempotent backfill SQL.
/// The DML-only test role deliberately cannot issue schema DDL.
async fn admin_connection() -> deadpool_postgres::Object {
    let url = test_support::process_admin_url();
    let state = AppState::new(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("1".into()),
            _ => None,
        })
        .unwrap(),
    )
    .unwrap();
    state.pool.get().await.unwrap()
}

async fn run_global_cbl_fixture(
    state: &AppState,
    fixture: &str,
) -> Result<(), tokio_postgres::Error> {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(fixture).await?;
    let admin = admin_connection().await;
    let migration_sql =
        include_str!("../../migrate/migrations/V13__global_cbl_backfill_identity_keys.sql");
    admin.batch_execute(migration_sql).await?;
    Ok(())
}

fn global_cbl_fixture(name: &str) -> &'static str {
    match name {
        "equivalent_user2_first" => {
            include_str!("fixtures/global_cbl/equivalent_user2_first.sql")
        }
        _ => panic!("unknown global CBL migration fixture: {name}"),
    }
}

#[tokio::test]
async fn upgraded_adoption_keeps_its_personal_mode_and_identity_after_preflight() {
    use comicpile_roll_service::global_cbl::cutover::preflight;
    let (state, _guard) = setup().await;
    run_global_cbl_fixture(&state, global_cbl_fixture("equivalent_user2_first"))
        .await
        .unwrap();
    let mut conn = state.pool.get().await.unwrap();
    assert!(preflight(&mut conn).await.unwrap().is_empty());
    conn.execute(
        "UPDATE custom_cbl_lists SET mode = 'strict' WHERE id = 629002",
        &[],
    )
    .await
    .unwrap();
    let source = "SELECT to_jsonb(s)::text FROM custom_cbl_source_links s WHERE s.custom_cbl_list_id = 629002";
    let before: String = conn.query_one(source, &[]).await.unwrap().get(0);
    let result = preflight(&mut conn).await.unwrap();
    assert_eq!(result.len(), 1);
    assert!(result[0].valid, "{result:?}");
    assert_eq!(result[0].user_id, 628902);
    assert_eq!(result[0].differences.len(), 1);
    assert_eq!(result[0].differences[0].list_id, 629002);
    assert_eq!(result[0].differences[0].personal, "strict");
    assert_eq!(result[0].differences[0].template, "loose");
    let after: String = conn.query_one(source, &[]).await.unwrap().get(0);
    assert_eq!(before, after);
}

#[tokio::test]
async fn migration_fixture_preserves_identity_order_customizations_and_source_revision() {
    let (state, _guard) = setup().await;
    run_global_cbl_fixture(&state, global_cbl_fixture("equivalent_user2_first"))
        .await
        .unwrap();
    let conn = state.pool.get().await.unwrap();

    let source_definitions: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definitions \
             WHERE definition_key LIKE 'source_list:628981:%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        source_definitions, 2,
        "intentional source adaptation remains distinct"
    );

    let authority = conn
        .query_one(
            "SELECT authority_user_id, authority_custom_cbl_list_id, mode::text, \
                    source_revision_sha, source_content_hash \
             FROM public.global_cbl_definitions \
             WHERE authority_custom_cbl_list_id = 629001",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        authority.get::<_, i32>(0),
        1,
        "user 1 wins despite later insertion"
    );
    assert_eq!(authority.get::<_, i32>(1), 629001);
    assert_eq!(authority.get::<_, String>(2), "loose");
    assert_eq!(
        authority.get::<_, Option<String>>(3).as_deref(),
        Some("fixture-source-revision-2")
    );
    assert_eq!(
        authority.get::<_, Option<String>>(4).as_deref(),
        Some("source-content-hash-2")
    );

    let identity_sequence: Vec<(i32, String, String)> = conn
        .query(
            "SELECT e.position, ei.external_id, e.gate::text \
             FROM public.global_cbl_definition_entries e \
             JOIN public.global_cbl_definitions d ON d.id = e.definition_id \
             JOIN public.external_identities ei ON ei.id = e.external_issue_identity_id \
             WHERE d.authority_custom_cbl_list_id = 629001 ORDER BY e.position",
            &[],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();
    assert_eq!(
        identity_sequence,
        vec![
            (1, "fixture-issue-1".to_string(), "none".to_string()),
            (
                2,
                "fixture-annual-1".to_string(),
                "after_previous".to_string()
            ),
            (3, "fixture-variant-a".to_string(), "hold".to_string()),
        ],
        "annuals and variants remain ordered as distinct canonical issue identities"
    );

    let customized = conn
        .query_one(
            "SELECT mode::text FROM public.global_cbl_definitions \
             WHERE authority_custom_cbl_list_id = 629003",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(customized.get::<_, String>(0), "strict");
    let customized_order: Vec<String> = conn
        .query(
            "SELECT ei.external_id FROM public.global_cbl_definition_entries e \
             JOIN public.global_cbl_definitions d ON d.id=e.definition_id \
             JOIN public.external_identities ei ON ei.id=e.external_issue_identity_id \
             WHERE d.authority_custom_cbl_list_id=629003 ORDER BY e.position",
            &[],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        customized_order,
        vec!["fixture-variant-a", "fixture-annual-1", "fixture-issue-1"]
    );

    let same_name_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definitions WHERE name='Shared Name'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        same_name_count, 2,
        "different same-name definitions are distinct"
    );

    let unresolved = conn
        .query_one(
            "SELECT ur.series_name, ur.issue_number, \
                    public.mapping_evidence_as_json(me.id)->>'reason' \
             FROM public.global_cbl_definition_unresolved_references ur \
             JOIN public.mapping_evidence me ON me.unresolved_reference_id = ur.id \
             WHERE ur.definition_id = (SELECT id FROM public.global_cbl_definitions \
                                    WHERE authority_custom_cbl_list_id=629001)",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(unresolved.get::<_, String>(0), "Unmapped Series");
    assert_eq!(unresolved.get::<_, String>(1), "Unmapped");
    assert_eq!(
        unresolved.get::<_, String>(2),
        "missing_external_issue_identity"
    );

    let personal_skip_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.custom_cbl_entries WHERE list_id=629002 AND skipped",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        personal_skip_count, 1,
        "personal progress remains on its legacy adoption"
    );

    let conflict = conn
        .query_one(
            "SELECT c.losing_custom_cbl_list_id, c.winning_custom_cbl_list_id, c.reason \
             FROM public.global_cbl_definition_conflicts c \
             JOIN public.global_cbl_definitions d ON d.id = c.definition_id \
             WHERE c.losing_custom_cbl_list_id = 629002",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(conflict.get::<_, i32>(0), 629002);
    assert_eq!(
        conflict.get::<_, i32>(1),
        629001,
        "losing equivalent list must point at the winning authority list"
    );
    assert_eq!(
        conflict.get::<_, String>(2),
        "equivalent_definition_key_preferred_user_1",
        "conflict must retain the equivalent-definition precedence reason"
    );

    // A source adoption receipt is a user-owned durable reference and must not
    // be rewritten or dropped by the shared-definition backfill.
    let receipt = conn
        .query_one(
            "SELECT request_fingerprint \
             FROM public.cbl_adoption_receipts \
             WHERE id = 629020 AND user_id = 1 AND cbl_source_list_id = 628981",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        receipt.get::<_, String>(0),
        "fixture-request-fingerprint",
        "shared-definition backfill keeps the source adoption receipt"
    );
}

#[tokio::test]
async fn migration_fixture_retries_changed_source_revision_without_changing_stable_references() {
    let (state, _guard) = setup().await;
    run_global_cbl_fixture(&state, global_cbl_fixture("equivalent_user2_first"))
        .await
        .unwrap();
    let conn = state.pool.get().await.unwrap();
    let before = conn
        .query_one(
            "SELECT d.id, d.definition_key, a.definition_id, a.user_id, \
                    public.global_cbl_migration_snapshot_json(s.id)->>'name' \
             FROM public.global_cbl_definitions d \
             JOIN public.global_cbl_definition_adoptions a ON a.definition_id=d.id \
             JOIN public.global_cbl_migration_snapshots s ON s.custom_cbl_list_id=a.custom_cbl_list_id \
             WHERE a.custom_cbl_list_id=629001",
            &[],
        )
        .await
        .unwrap();
    let before_id: i32 = before.get(0);
    let before_key: String = before.get(1);
    let before_adoption_id: i32 = before.get(2);
    let before_snapshot_name: String = before.get(4);
    let before_entry_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_entries WHERE definition_id=$1",
            &[&before_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        before_entry_count, 4,
        "all authored positions, including unmapped, are retained"
    );

    // A newer source revision changes hashes without changing its stable source
    // identity. Existing definition/adoption/snapshot references must remain.
    conn.batch_execute(
        "UPDATE public.custom_cbl_source_links \
         SET source_revision_sha='fixture-source-revision-3', source_content_hash='source-content-hash-3' \
         WHERE custom_cbl_list_id=629001; \
         UPDATE public.cbl_source_lists \
         SET revision_sha='fixture-source-revision-3', content_hash='source-content-hash-3' \
         WHERE id=628981; \
         UPDATE public.cbl_sources SET revision_sha='fixture-source-revision-3' WHERE id=628980;",
    )
    .await
    .unwrap();
    let admin = admin_connection().await;
    admin
        .batch_execute(include_str!(
            "../../migrate/migrations/V13__global_cbl_backfill_identity_keys.sql"
        ))
        .await
        .unwrap();

    let after = conn
        .query_one(
            "SELECT d.id, d.definition_key, a.definition_id, \
                    d.source_revision_sha, d.source_content_hash, \
                    public.global_cbl_migration_snapshot_json(s.id)->>'name' \
             FROM public.global_cbl_definitions d \
             JOIN public.global_cbl_definition_adoptions a ON a.definition_id=d.id \
             JOIN public.global_cbl_migration_snapshots s ON s.custom_cbl_list_id=a.custom_cbl_list_id \
             WHERE a.custom_cbl_list_id=629001",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(after.get::<_, i32>(0), before_id);
    assert_eq!(after.get::<_, String>(1), before_key);
    assert_eq!(after.get::<_, i32>(2), before_adoption_id);
    assert_eq!(
        after.get::<_, Option<String>>(3).as_deref(),
        Some("fixture-source-revision-3")
    );
    assert_eq!(
        after.get::<_, Option<String>>(4).as_deref(),
        Some("source-content-hash-3")
    );
    assert_eq!(
        after.get::<_, String>(5),
        before_snapshot_name,
        "immutable evidence is unchanged"
    );

    let source_link_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_source_links \
             WHERE definition_id=$1 AND cbl_source_list_id=628981",
            &[&before_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(source_link_count, 1);
    let unresolved_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_unresolved_references \
             WHERE definition_id=$1",
            &[&before_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        unresolved_count, 1,
        "retry cannot erase unresolved evidence"
    );
}

#[tokio::test]
async fn failed_migration_backfill_rolls_back_partial_definitions_and_keeps_source_rows() {
    let (state, _guard) = setup().await;
    let fixture = global_cbl_fixture("equivalent_user2_first");
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(fixture).await.unwrap();

    // An invalid mode makes the corrected backfill fail partway through. The
    // explicit transaction models refinery's per-migration atomic boundary.
    let admin = admin_connection().await;
    let error = admin
        .batch_execute(&format!(
            "BEGIN; ALTER TABLE public.custom_cbl_lists DROP CONSTRAINT ck_custom_cbl_lists_mode; \
             UPDATE public.custom_cbl_lists SET mode='broken' WHERE id=629001; {} COMMIT;",
            include_str!("../../migrate/migrations/V13__global_cbl_backfill_identity_keys.sql")
        ))
        .await
        .expect_err("the deliberately invalid source row must reject backfill");
    let db_error = error
        .as_db_error()
        .expect("invalid mode must be rejected by PostgreSQL, not a transport error");
    assert_eq!(
        db_error.constraint(),
        Some("ck_global_cbl_definitions_mode"),
        "the shared-definition mode constraint must be the failure point"
    );
    admin.batch_execute("ROLLBACK").await.unwrap();

    // PostgreSQL aborts the encompassing transaction: no shared artifacts or
    // modified source row leak from the failed attempt.
    let lists: i64 = conn
        .query_one("SELECT count(*) FROM public.custom_cbl_lists", &[])
        .await
        .unwrap()
        .get(0);
    let definitions: i64 = conn
        .query_one("SELECT count(*) FROM public.global_cbl_definitions", &[])
        .await
        .unwrap()
        .get(0);
    let original_mode: String = conn
        .query_one(
            "SELECT mode FROM public.custom_cbl_lists WHERE id=629001",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(lists, 5);
    assert_eq!(
        definitions, 0,
        "failed transaction must not leak definitions"
    );
    assert_eq!(
        original_mode, "loose",
        "fixture data rolls back with the failed migration"
    );

    admin
        .batch_execute(include_str!(
            "../../migrate/migrations/V13__global_cbl_backfill_identity_keys.sql"
        ))
        .await
        .unwrap();
    let recovered: i64 = conn
        .query_one("SELECT count(*) FROM public.global_cbl_definitions", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        recovered, 4,
        "retry recovers definitions after removing failure condition"
    );
    let evidence: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_migration_snapshots",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        evidence, 5,
        "successful recovery records every list snapshot"
    );
}
