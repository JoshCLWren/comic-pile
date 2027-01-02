//! The compact snapshot must answer exactly as the full snapshot does.
use super::*;
use crate::{
    AppState,
    auth::AuthenticatedUser,
    db,
    option_inputs::{load_option_diagnostics, validated_contained},
    reading_constraints::pool_reason,
    reading_graph::ReadingGraphStatus,
    test_support,
};
use rand::{SeedableRng, rngs::StdRng};
use std::{collections::BTreeSet, fmt::Write};

mod graph_parity;
mod queue_facts;
mod read_next_parity;

/// The owner's budget for one action (#7616).
const ACTION_BUDGET_BYTES: usize = 100 * 1024;
const LIBRARIES: i32 = 400;

fn statement() -> String {
    format!(
        "WITH me AS (SELECT $1::int AS user_id),\n{}\nSELECT value::text FROM snapshot",
        compact_snapshot_ctes()
    )
}

async fn load_compact(state: &AppState, user_id: i32) -> (OptionInputs, usize) {
    let conn = db::checkout(state).await.expect("connection");
    let row = conn
        .query_one(&statement(), &[&user_id])
        .await
        .expect("compact snapshot");
    let encoded: String = row.get(0);
    let compact = serde_json::from_str(&encoded).expect("decode compact snapshot");
    let inputs = assemble_compact(compact).expect("assemble");
    (inputs, encoded.len())
}

async fn load_full(state: &AppState, user_id: i32) -> OptionInputs {
    load_option_diagnostics(state, AuthenticatedUser::for_test(user_id))
        .await
        .expect("full snapshot")
}

/// Everything the Roll pool reads from a snapshot, or `None` when both loaders
/// must refuse it.
#[derive(Debug, PartialEq)]
struct Answer {
    eligible: Vec<(i32, i32, i32)>,
    /// Each queued series' next issue, whether it is blocked, and its date.
    frontiers: Vec<(i32, i32, bool, Option<String>)>,
    pool_reason: String,
    graph_status: String,
}

fn answer(inputs: OptionInputs) -> Option<Answer> {
    let validated = validated_contained(inputs).ok()?;
    let candidates = validated.eligible_frontiers().ok()?;
    Some(Answer {
        frontiers: validated
            .frontier_blockers()
            .ok()?
            .into_iter()
            .map(|f| {
                (
                    f.thread_id,
                    f.issue_id,
                    !f.unsatisfied.is_empty(),
                    f.release_date,
                )
            })
            .collect(),
        pool_reason: format!("{:?}", pool_reason(validated.inputs(), &candidates)),
        graph_status: ReadingGraphStatus::of(validated.inputs(), Some(&validated))
            .as_str()
            .to_string(),
        eligible: candidates
            .into_iter()
            .map(|c| (c.thread_id, c.issue_id, c.queue_position))
            .collect(),
    })
}

/// Volume identities, with spellings that normalize to the same volume.
const VOLUMES: [(i32, &str, &str, &str); 7] = [
    (1, "comicvine", "series", "4050-100"),
    (2, "comicvine", "series", "4050-200"),
    (3, "comicvine", "series", "4050-300"),
    (4, "comicvine", "series", "0100"),
    (5, "metron", "series", "0100"),
    (6, "comicvine", "issue", "4000-9"),
    (7, "comicvine", "series", "4050-x1"),
];
const EXCLUDED_SPELLINGS: [(&str, &str); 6] = [
    ("ComicVine", "100"),
    ("comicvine", " 4050-0200 "),
    ("comicvine", "4050-300"),
    ("metron", "0100"),
    ("metron", "100"),
    ("comicvine", "4050-x1"),
];

mod fixture;
use fixture::write_library;

/// Shared catalog rows every random library draws from.
fn shared_rows() -> String {
    let mut sql = String::new();
    for (id, provider, kind, external) in VOLUMES {
        let _ = writeln!(
            sql,
            "INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ({id}, '{provider}', '{kind}', '{external}', '{{}}'::json, NOW(), NOW());"
        );
    }
    for (id, metadata) in [
        (
            21,
            "json_build_object('store_date', to_char(NOW() + INTERVAL '30 days', 'YYYY-MM-DD'))",
        ),
        (
            22,
            "json_build_object('store_date', to_char(NOW() - INTERVAL '30 days', 'YYYY-MM-DD'))",
        ),
        (
            23,
            "json_build_object('store_date', '2026-99-99', 'volume_id', '4050-0100')",
        ),
        (
            24,
            "json_build_object('volume', json_build_object('id', 200))",
        ),
        (
            25,
            "json_build_object('store_date', to_char(NOW() + INTERVAL '30 days', 'YYYY-MM-DD') || 'T23:30:00-05:00')",
        ),
    ] {
        let _ = writeln!(
            sql,
            "INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ({id}, 'comicvine', 'issue', '4000-{id}', {metadata}, NOW(), NOW());"
        );
    }
    for id in 1..3 {
        let _ = writeln!(
            sql,
            "INSERT INTO tags (id, name, normalized_name, scope, color, created_at, updated_at)
             VALUES ({id}, 'tag {id}', 'tag {id}', 'global', '#000000', NOW(), NOW());"
        );
    }
    sql
}

#[tokio::test]
async fn compact_and_full_snapshots_give_the_same_answers() {
    let state = test_support::test_state(2).await.expect("test database");
    let _guard = test_support::reset_for_test(&state).await;
    let mut rng = StdRng::seed_from_u64(7785);
    let mut sql = shared_rows();
    for user in 1..=LIBRARIES {
        write_library(&mut sql, user, &mut rng);
    }
    queue_facts::write_two_issue_library(&mut sql, LIBRARIES + 1);
    db::checkout(&state)
        .await
        .expect("connection")
        .batch_execute(&sql)
        .await
        .expect("seed random libraries");

    let mut seen = BTreeSet::new();
    let mut trimmed = 0;
    for user in 1..=LIBRARIES {
        let full = load_full(&state, user).await;
        let (compact, _) = load_compact(&state, user).await;
        assert_eq!(compact.unresolved, full.unresolved, "library {user}");
        assert_eq!(
            queue_facts::gates(&compact),
            queue_facts::gates(&full),
            "library {user}"
        );
        if queue_facts::assert_page_facts(&state, user, &compact, &full).await {
            seen.insert("own series order".into());
        }
        seen.extend(queue_facts::assert_explanations(&state, user, &compact, &full).await);
        trimmed += usize::from(compact.core.issues.len() < full.core.issues.len());
        let (full, compact) = (answer(full), answer(compact));
        assert_eq!(compact, full, "library {user}");
        match full {
            Some(full) => {
                seen.insert(full.pool_reason);
                seen.insert(full.graph_status);
                if full.frontiers.iter().any(|f| f.3.is_some()) {
                    seen.insert("future release".into());
                }
                if full.frontiers.iter().any(|f| f.2) {
                    seen.insert("blocked".into());
                }
            }
            None => {
                seen.insert("refused".into());
            }
        }
    }
    if queue_facts::assert_series_waits_on_itself(&state, LIBRARIES + 1).await {
        seen.insert("own series order".into());
    }
    // The comparison proves nothing about a shape the generator never built.
    for shape in [
        "Ready",
        "NoSeries",
        "AllBlocked",
        "AllCompleted",
        "AllOutOfPool",
        "AllFilteredOut",
        "ok",
        "cycle",
        "refused",
        "future release",
        "blocked",
        "own series order",
        "explained available",
        "explained blocked",
        "explained complete",
        "explained strict_order",
        "explained hold",
        "explained after_previous",
        "explained prerequisite",
        "explained reading_cycle",
        "explained release_date",
    ] {
        assert!(seen.contains(shape), "no library covered {shape}: {seen:?}");
    }
    assert!(trimmed > 100, "only {trimmed} libraries were trimmed");
}

#[tokio::test]
async fn a_large_library_fits_the_action_budget() {
    let state = test_support::test_state(2).await.expect("test database");
    let _guard = test_support::reset_for_test(&state).await;
    // 1,000 series of ten issues: half are linked by 40 lists of 60 entries.
    db::checkout(&state)
        .await
        .expect("connection")
        .batch_execute(
            r#"
            INSERT INTO users (id, username, created_at)
            VALUES (1, 'large', NOW()), (2, 'other', NOW());
            INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
            SELECT 10000 + n, 1, 'Series ' || n, 5, n, 'active', NOW() FROM generate_series(1, 1000) n;
            INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
            VALUES (20000, 2, 'Not yours', 1, 1, 'active', NOW());
            INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
            SELECT 100000 + n * 10 + p, 10000 + n, p::text,
                   CASE WHEN p < 5 THEN 'read' ELSE 'unread' END, NOW(), p
            FROM generate_series(1, 1000) n, generate_series(0, 9) p;
            INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
            VALUES (900000, 20000, '1', 'unread', NOW(), 1);
            INSERT INTO custom_cbl_lists (id, user_id, name, created_at, updated_at, mode)
            SELECT n, 1, 'List ' || n, NOW(), NOW(), 'strict' FROM generate_series(1, 40) n;
            INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at, gate, skipped)
            SELECT 1 + e / 60, 100010 + (e * 7 % 500) * 10 + e / 500, e % 60 + 1, NOW(), 'none', false
            FROM generate_series(0, 2399) e;
            "#,
        )
        .await
        .expect("seed large library");
    let full = load_full(&state, 1).await;
    let (compact, bytes) = load_compact(&state, 1).await;
    assert!(
        compact.core.threads.iter().all(|thread| thread.id != 20000),
        "another reader's series must never be loaded"
    );
    let compact = answer(compact).expect("compact answer");
    assert_eq!(Some(&compact), answer(full).as_ref());
    assert!(!compact.eligible.is_empty());
    assert!(bytes <= ACTION_BUDGET_BYTES, "snapshot is {bytes} bytes");
}

#[tokio::test]
async fn both_snapshots_refuse_the_same_number_of_tag_matches() {
    let state = test_support::test_state(2).await.expect("test database");
    let _guard = test_support::reset_for_test(&state).await;
    // Two tags on one series: reader 1 is at the cap, reader 2 one issue over.
    let at_cap = crate::reading_constraints::MAX_SNAPSHOT_TAG_HITS / 2;
    db::checkout(&state)
        .await
        .expect("connection")
        .batch_execute(&format!(
            "{}
            INSERT INTO users (id, username, created_at)
            SELECT u, 'reader ' || u, NOW() FROM generate_series(1, 2) u;
            INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
            SELECT u, u, 'Series', 1, 1, 'active', NOW() FROM generate_series(1, 2) u;
            INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
            SELECT u * 100000 + n, u, n::text, 'unread', NOW(), n
            FROM generate_series(1, 2) u, generate_series(1, {at_cap} + u - 1) n;
            INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
            SELECT t, NOW(), NULL, u, NULL FROM generate_series(1, 2) u, generate_series(1, 2) t;
            INSERT INTO roll_tag_filters (user_id, include_mode, updated_at)
            SELECT u, 'any', NOW() FROM generate_series(1, 2) u;
            INSERT INTO roll_tag_filter_tags (user_id, tag_id, mode)
            SELECT u, tag_id, 'include'
            FROM generate_series(1, 2) u, unnest(ARRAY[1, 2]) AS tag_id;",
            shared_rows()
        ))
        .await
        .expect("seed heavily tagged series");

    let full = load_full(&state, 1).await;
    let (compact, _) = load_compact(&state, 1).await;
    let compact = answer(compact).expect("a read at the cap is answered");
    assert_eq!(Some(compact), answer(full));

    let full = load_option_diagnostics(&state, AuthenticatedUser::for_test(2)).await;
    assert!(matches!(full, Err(crate::ApiError::Unprocessable(_))));
    let row = db::checkout(&state)
        .await
        .expect("connection")
        .query_one(&statement(), &[&2])
        .await
        .expect("compact snapshot");
    let compact = serde_json::from_str(row.get(0)).expect("decode compact snapshot");
    let refused = assemble_compact(compact);
    assert!(matches!(refused, Err(crate::ApiError::Unprocessable(_))));
}
