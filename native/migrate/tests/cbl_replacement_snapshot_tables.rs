#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for the #7647 additive normalization
//! (`U1797813254__cbl_replacement_snapshot_tables`): the typed tables reproduce
//! exactly what the snapshot JSON held, a replay copies nothing twice,
//! malformed payloads abort the migration before anything is copied, and the
//! real FKs cascade.

#[path = "support/migration_scratch.rs"]
mod migration_scratch;

use migration_scratch::*;

#[tokio::test]
async fn replacement_snapshot_tables_backfill_round_trip_and_cascade() {
    let migrations = real_migrations();
    let version = target_version(&migrations);
    let prior = refinery_migrations(&migrations_before(&migrations, version), None);
    // Only migrations through the one under test (#7647): later migrations
    // (#7661's drop) remove the JSON columns this round-trip compares
    // against, so they must not run before the comparison.
    let all: Vec<refinery::Migration> = migrations
        .iter()
        .filter(|(candidate, _, _)| *candidate <= version)
        .map(|(_, name, sql)| refinery::Migration::unapplied(name, sql).unwrap())
        .collect();

    let db = Scratch::create().await;
    let mut client = db.client().await;
    run_migrations(&mut client, &prior).await;
    seed_snapshots(&client).await;
    run_migrations(&mut client, &all).await;

    assert_eq!(count(&client, "cbl_replacement_states").await, 4);
    assert_eq!(count(&client, "cbl_replacement_state_entries").await, 4);
    assert_eq!(
        count(&client, "cbl_replacement_state_checkpoint_targets").await,
        3
    );
    assert_eq!(
        count(&client, "cbl_replacement_state_overlap_decisions").await,
        1
    );
    assert_eq!(count(&client, "cbl_replacement_result_issues").await, 4);
    assert_eq!(count(&client, "cbl_replacement_undo_responses").await, 1);
    let undo_updated_at: String = client
        .query_one(
            "SELECT updated_at::text FROM public.cbl_replacement_undo_responses
             WHERE snapshot_id = 764740",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(undo_updated_at, "2026-12-20 23:00:00+00");

    let states: Vec<(i32, String, String, String, Option<String>, bool)> = client
        .query(
            "SELECT snapshot_id, side, name, mode, description,
                    updated_at IS NOT DISTINCT FROM '2026-12-20T22:00:00.123456Z'::timestamptz
             FROM public.cbl_replacement_states ORDER BY snapshot_id, side",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| {
            (
                row.get(0),
                row.get(1),
                row.get(2),
                row.get(3),
                row.get(4),
                row.get(5),
            )
        })
        .collect();
    assert_eq!(
        states,
        vec![
            (
                764740,
                "after".into(),
                "Alpha Flight".into(),
                "strict".into(),
                None,
                true
            ),
            (
                764740,
                "before".into(),
                "Alpha Flight".into(),
                "loose".into(),
                Some("target".into()),
                false
            ),
            (
                764741,
                "after".into(),
                "Alpha Flight".into(),
                "unordered".into(),
                Some("kept".into()),
                false
            ),
            (
                764741,
                "before".into(),
                "Alpha Flight".into(),
                "unordered".into(),
                None,
                false
            ),
        ]
    );

    let entries: Vec<(i32, String, i32, i32, String, bool, bool)> = client
        .query(
            "SELECT snapshot_id, side, position, issue_id, gate, is_checkpoint, skipped
             FROM public.cbl_replacement_state_entries ORDER BY snapshot_id, side, position",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| {
            (
                row.get(0),
                row.get(1),
                row.get(2),
                row.get(3),
                row.get(4),
                row.get(5),
                row.get(6),
            )
        })
        .collect();
    assert_eq!(
        entries,
        vec![
            (
                764740,
                "after".into(),
                0,
                764712,
                "after_previous".into(),
                false,
                false
            ),
            (
                764740,
                "before".into(),
                0,
                764710,
                "hold".into(),
                true,
                true
            ),
            (
                764740,
                "before".into(),
                1,
                764711,
                "none".into(),
                false,
                false
            ),
            (
                764741,
                "after".into(),
                0,
                764710,
                "none".into(),
                false,
                false
            ),
        ]
    );

    let targets: Vec<(i32, String, i32, i32)> = client
        .query(
            "SELECT snapshot_id, side, entry_position, issue_id
             FROM public.cbl_replacement_state_checkpoint_targets
             ORDER BY snapshot_id, side, entry_position, issue_id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    assert_eq!(
        targets,
        vec![
            (764740, "after".into(), 0, 764710),
            (764740, "after".into(), 0, 764711),
            (764740, "before".into(), 0, 764711),
        ]
    );

    let results: Vec<(i32, String, i32, i32)> = client
        .query(
            "SELECT snapshot_id, kind, position, issue_id
             FROM public.cbl_replacement_result_issues
             ORDER BY snapshot_id, kind, position",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    assert_eq!(
        results,
        vec![
            (764740, "applied".into(), 0, 764712),
            (764740, "preserved_manual".into(), 0, 764710),
            (764740, "restored".into(), 0, 764711),
            (764740, "restored".into(), 1, 764710),
        ]
    );

    // Round-trip: rebuild each state from the typed rows (series_name and
    // issue_number come from the joined tables) and compare with the JSON the
    // columns still hold. updated_at compares as a timestamp, not a text format.
    let mismatches: i64 = client
        .query_one(
            r#"
            WITH rebuilt AS (
                SELECT state.snapshot_id, state.side,
                       jsonb_build_object(
                           'name', state.name,
                           'description', state.description,
                           'mode', state.mode,
                           'entries', coalesce((
                               SELECT jsonb_agg(jsonb_build_object(
                                   'issue_id', entry.issue_id,
                                   'position', entry.position,
                                   'series_name', thread.title,
                                   'issue_number', issue.issue_number,
                                   'is_checkpoint', entry.is_checkpoint,
                                   'checkpoint_target_issue_ids', coalesce((
                                       SELECT jsonb_agg(target.issue_id ORDER BY target.issue_id)
                                       FROM public.cbl_replacement_state_checkpoint_targets AS target
                                       WHERE target.snapshot_id = entry.snapshot_id
                                         AND target.side = entry.side
                                         AND target.entry_position = entry.position
                                   ), '[]'::jsonb),
                                   'gate', entry.gate,
                                   'skipped', entry.skipped
                               ) ORDER BY entry.position)
                               FROM public.cbl_replacement_state_entries AS entry
                               JOIN public.issues AS issue ON issue.id = entry.issue_id
                               JOIN public.threads AS thread ON thread.id = issue.thread_id
                               WHERE entry.snapshot_id = state.snapshot_id
                                 AND entry.side = state.side
                           ), '[]'::jsonb),
                           'overlap_decisions', coalesce((
                               SELECT jsonb_agg(jsonb_build_object(
                                   'continuing_external_identity_id', decision.continuing_external_identity_id,
                                   'waiting_external_identity_id', decision.waiting_external_identity_id
                               ) ORDER BY decision.continuing_external_identity_id,
                                          decision.waiting_external_identity_id)
                               FROM public.cbl_replacement_state_overlap_decisions AS decision
                               WHERE decision.snapshot_id = state.snapshot_id
                                 AND decision.side = state.side
                           ), '[]'::jsonb)
                       ) || CASE WHEN state.updated_at IS NULL THEN '{}'::jsonb
                                 ELSE jsonb_build_object('updated_at', state.updated_at) END AS payload
                FROM public.cbl_replacement_states AS state
            )
            SELECT count(*)
            FROM rebuilt
            JOIN public.custom_cbl_replacement_snapshots AS snapshot
              ON snapshot.id = rebuilt.snapshot_id
            CROSS JOIN LATERAL (
                SELECT CASE rebuilt.side
                    WHEN 'before' THEN snapshot.before_state_json
                    ELSE snapshot.after_state_json
                END AS original
            ) AS source
            WHERE (rebuilt.payload - 'updated_at') IS DISTINCT FROM (source.original - 'updated_at')
               OR (rebuilt.payload ? 'updated_at') IS DISTINCT FROM (source.original ? 'updated_at')
               OR (rebuilt.payload ->> 'updated_at')::timestamptz
                  IS DISTINCT FROM (source.original ->> 'updated_at')::timestamptz
            "#,
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        mismatches, 0,
        "typed rows must reproduce the JSON state exactly"
    );

    // The stored response id arrays are reproduced from the result rows too.
    let response_mismatches: i64 = client
        .query_one(
            r#"
            WITH rebuilt AS (
                SELECT snapshot.id,
                       jsonb_build_object(
                           'applied', coalesce((SELECT jsonb_agg(result.issue_id ORDER BY result.position)
                               FROM public.cbl_replacement_result_issues AS result
                               WHERE result.snapshot_id = snapshot.id AND result.kind = 'applied'),
                               '[]'::jsonb),
                           'preserved_manual', coalesce((SELECT jsonb_agg(result.issue_id ORDER BY result.position)
                               FROM public.cbl_replacement_result_issues AS result
                               WHERE result.snapshot_id = snapshot.id AND result.kind = 'preserved_manual'),
                               '[]'::jsonb),
                           'restored', coalesce((SELECT jsonb_agg(result.issue_id ORDER BY result.position)
                               FROM public.cbl_replacement_result_issues AS result
                               WHERE result.snapshot_id = snapshot.id AND result.kind = 'restored'),
                               '[]'::jsonb)
                       ) AS payload,
                       jsonb_build_object(
                           'applied', coalesce(snapshot.response_json -> 'applied_issue_ids', '[]'::jsonb),
                           'preserved_manual', coalesce(snapshot.response_json -> 'preserved_manual_issue_ids', '[]'::jsonb),
                           'restored', coalesce(snapshot.undo_response_json -> 'restored_issue_ids', '[]'::jsonb)
                       ) AS original
                FROM public.custom_cbl_replacement_snapshots AS snapshot
            )
            SELECT count(*) FROM rebuilt WHERE payload IS DISTINCT FROM original
            "#,
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        response_mismatches, 0,
        "typed result rows must reproduce the responses"
    );

    // Idempotent re-run: forget the version so the same SQL executes again.
    client
        .execute(
            "DELETE FROM public.refinery_schema_history WHERE version = $1",
            &[&version],
        )
        .await
        .unwrap();
    run_migrations(&mut client, &all).await;
    assert_eq!(count(&client, "cbl_replacement_states").await, 4);
    assert_eq!(count(&client, "cbl_replacement_state_entries").await, 4);
    assert_eq!(count(&client, "cbl_replacement_result_issues").await, 4);
    assert_eq!(count(&client, "cbl_replacement_undo_responses").await, 1);

    // Real FKs: dropping the snapshot removes every child; dropping an Issue
    // removes the rows that reference it.
    client
        .execute(
            "DELETE FROM public.custom_cbl_replacement_snapshots WHERE id = 764740",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(count(&client, "cbl_replacement_states").await, 2);
    assert_eq!(count(&client, "cbl_replacement_state_entries").await, 1);
    assert_eq!(
        count(&client, "cbl_replacement_state_checkpoint_targets").await,
        0
    );
    assert_eq!(
        count(&client, "cbl_replacement_state_overlap_decisions").await,
        0
    );
    assert_eq!(count(&client, "cbl_replacement_result_issues").await, 0);
    assert_eq!(count(&client, "cbl_replacement_undo_responses").await, 0);
    client
        .execute("DELETE FROM public.issues WHERE id = 764710", &[])
        .await
        .unwrap();
    assert_eq!(count(&client, "cbl_replacement_state_entries").await, 0);
    client
        .execute(
            "DELETE FROM public.custom_cbl_replacement_snapshots WHERE id = 764741",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(count(&client, "cbl_replacement_states").await, 0);

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn malformed_payloads_abort_the_migration_before_any_copy() {
    for case in [
        "entries not array",
        "dangling entry issue",
        "dangling checkpoint target",
        "dangling response issue",
        "unparseable undo response updated_at",
        "unparseable updated_at",
    ] {
        let migrations = real_migrations();
        let version = target_version(&migrations);
        let prior = refinery_migrations(&migrations_before(&migrations, version), None);
        let all = refinery_migrations(&migrations, None);

        let db = Scratch::create().await;
        let mut client = db.client().await;
        run_migrations(&mut client, &prior).await;
        seed_snapshots(&client).await;
        malformed_snapshot(&client, case).await;

        let mut runner = refinery::Runner::new(&all);
        runner.set_migration_table_name("public.refinery_schema_history");
        let error = runner.run_async(&mut client).await.unwrap_err();
        // Refinery's Display keeps only the top-level kind, so read the whole
        // source chain to see the PostgreSQL message the migration raised.
        let mut chain = error.to_string();
        let mut source = std::error::Error::source(&error);
        while let Some(cause) = source {
            chain.push_str(": ");
            chain.push_str(&cause.to_string());
            source = cause.source();
        }
        assert!(
            chain.contains("normalization refused"),
            "{case}: expected the #7647 refusal, got {chain}"
        );
        let exists: bool = client
            .query_one(
                "SELECT to_regclass('public.cbl_replacement_states') IS NOT NULL",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert!(
            !exists,
            "{case}: the refused migration must not leave tables"
        );

        drop(client);
        db.drop_database().await;
    }
}
