//! Database oracle for C7. Cargo-nextest runs this against the migrated private test database.
#![cfg(test)]

use crate::auth::AuthenticatedUser;
use crate::reading_constraints::{constraint_edges, ConstraintEdge, Snapshot};
use crate::{option_inputs, test_support, AppState};
use std::collections::{BTreeMap, BTreeSet};

type Edge = (i32, i32, String);

fn kind(edge: &ConstraintEdge) -> &'static str {
    if edge.origin.starts_with("bypass via excluded issues") {
        "exclusion_bypass"
    } else if edge.prerequisite_origin.is_some() {
        "prerequisite"
    } else if edge.list_id.is_none() {
        assert!(edge.origin.ends_with(" series order"), "{edge:?}");
        "series_order"
    } else if edge.origin.ends_with(" strict order") {
        "list_order"
    } else if edge.origin.ends_with(" after_previous") {
        "after_previous"
    } else {
        assert!(edge.origin.ends_with(" hold"), "{edge:?}");
        "hold"
    }
}

async fn compare(state: &AppState, owner: i32, scenario: &str) -> BTreeSet<Edge> {
    let inputs = option_inputs::load_option_diagnostics(state, AuthenticatedUser::for_test(owner))
        .await
        .expect("load the canonical full snapshot");
    let snapshot = Snapshot::from_inputs(&inputs, &BTreeMap::new());
    let expected: BTreeSet<_> = constraint_edges(&snapshot)
        .expect("complete canonical stored edges (including cycles)")
        .into_iter()
        .map(|e| (e.source_issue_id, e.target_issue_id, kind(&e).to_owned()))
        .collect();
    let db = state.pool.get().await.unwrap();
    let rows = db
        .query(
            "SELECT source_issue_id,target_issue_id,edge_kind FROM public.reading_edges WHERE user_id=$1",
            &[&owner],
        )
        .await
        .unwrap();
    let actual: BTreeSet<Edge> = rows
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    assert_eq!(rows.len(), actual.len(), "{scenario}: duplicate typed edge");
    assert_eq!(actual, expected, "{scenario}");
    actual
}

#[tokio::test]
async fn stored_edges_match_full_snapshot_across_rule_fixtures_and_use_walk_indexes() {
    let state = test_support::test_state(5)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let (_, _, owner) = test_support::seeded_user::seed_user(&state, "edge-reader").await;
    let (_, _, other) = test_support::seeded_user::seed_user(&state, "edge-other").await;
    let mut db = state.pool.get().await.unwrap();
    db.batch_execute(&format!(
        "INSERT INTO threads(id,user_id,title,issues_remaining,queue_position,status,created_at)
         VALUES (101,{owner},'A',3,1,'active',now()),(102,{owner},'B',3,2,'active',now()),
                (103,{owner},'C',3,3,'active',now()),(104,{other},'Other',3,1,'active',now());
         INSERT INTO issues(id,thread_id,issue_number,position,status,created_at)
         SELECT t*10+p,t,p::text,p,'unread',now() FROM generate_series(101,104) t,
         generate_series(1,3) p;"
    ))
    .await
    .unwrap();
    let natural = compare(&state, owner, "natural").await;
    assert_eq!(natural.len(), 6);
    assert_eq!(compare(&state, other, "other owner").await.len(), 2);
    db.batch_execute(&format!(
        "INSERT INTO custom_cbl_lists(id,user_id,name,mode,created_at,updated_at)
         VALUES(201,{owner},'strict','strict',now(),now()),(202,{owner},'gates','loose',now(),now()),
               (203,{owner},'unordered','unordered',now(),now());
         INSERT INTO custom_cbl_entries(list_id,issue_id,position,gate,skipped,created_at) VALUES
         (201,1013,1,'none',false,now()),(201,1021,2,'none',false,now()),
         (201,1011,3,'none',false,now()),(201,1012,4,'none',true,now()),
         (202,1013,1,'none',false,now()),(202,1021,2,'hold',false,now()),
         (202,1022,3,'none',false,now()),(202,1023,4,'after_previous',false,now()),
         (203,1032,1,'none',false,now());
         INSERT INTO dependencies(source_issue_id,target_issue_id,origin,note,created_at) VALUES
         (1023,1013,'reader',NULL,now()),(1032,1022,NULL,'old handwritten rule',now()),
         (1011,1032,NULL,'canonical:rule:inert',now());"
    ))
    .await
    .unwrap();
    let authored = compare(
        &state,
        owner,
        "strict, soft fallbacks, unordered, holds, cyclic prerequisite",
    )
    .await;
    for k in [
        "series_order",
        "list_order",
        "hold",
        "after_previous",
        "prerequisite",
    ] {
        assert!(
            authored.iter().any(|e| e.2 == k),
            "fixture must exercise {k}"
        );
    }
    db.batch_execute(&format!(
        "DELETE FROM custom_cbl_entries WHERE list_id=203;
         INSERT INTO collection_exclusions(user_id,issue_id,created_at) VALUES({owner},1032,now());"
    ))
    .await
    .unwrap();
    assert!(compare(&state, owner, "excluded unread bridges")
        .await
        .contains(&(1031, 1033, "exclusion_bypass".into())));
    db.batch_execute("UPDATE issues SET status='read',read_at=now() WHERE id=1032")
        .await
        .unwrap();
    assert!(compare(&state, owner, "read excluded is not contracted")
        .await
        .contains(&(1031, 1032, "series_order".into())));
    db.batch_execute(&format!(
        "INSERT INTO external_identities(id,provider,entity_type,external_id,metadata_json,created_at,updated_at)
         VALUES(301,'comicvine','series','4050-0099','{{}}',now(),now()),
               (302,'comicvine','series','100','{{}}',now(),now());
         INSERT INTO thread_external_series_mappings(thread_id,external_identity_id,status,evidence_source,created_at,updated_at)
         VALUES(101,301,'confirmed','fixture',now(),now()),(102,302,'confirmed','fixture',now(),now());
         INSERT INTO custom_cbl_overlap_decisions(user_id,list_id,continuing_external_identity_id,waiting_external_identity_id,created_at,updated_at)
         VALUES({owner},201,301,302,now(),now());"
    ))
    .await
    .unwrap();
    let overlap = compare(&state, owner, "approved overlapping volumes").await;
    assert!(!overlap.contains(&(1021, 1011, "list_order".into())));
    db.batch_execute(&format!(
        "INSERT INTO collection_exclusions(user_id,provider,external_volume_id,created_at)
         VALUES({owner},'comicvine','99',now());"
    ))
    .await
    .unwrap();
    compare(&state, owner, "normalized volume exclusion").await;
    assert_eq!(compare(&state, other, "owner isolation").await.len(), 2);

    let tx = db.transaction().await.unwrap();
    tx.batch_execute("SET LOCAL enable_seqscan=off")
        .await
        .unwrap();
    let plan = tx
        .query(
            "EXPLAIN (COSTS OFF) SELECT source_issue_id,edge_kind FROM public.reading_edges
             WHERE user_id=$1 AND target_issue_id=$2",
            &[&owner, &1022_i32],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get::<_, String>(0))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        plan.contains("Index") && !plan.contains("Seq Scan"),
        "{plan}"
    );
    tx.rollback().await.unwrap();
}
