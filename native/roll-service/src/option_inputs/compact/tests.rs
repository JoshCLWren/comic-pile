//! The compact snapshot must answer exactly as the full snapshot does.
use super::*;
use crate::{
    auth::AuthenticatedUser,
    db,
    option_inputs::{load_option_diagnostics, validated_contained},
    reading_constraints::pool_reason,
    reading_graph::ReadingGraphStatus,
    test_support,
    AppState,
};
use rand::{rngs::StdRng, seq::SliceRandom, RngExt, SeedableRng};
use std::{collections::BTreeSet, fmt::Write};

mod queue_facts;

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
        .await.expect("full snapshot")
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

/// Write one random library. Ids are `user * 1000 + n`, so each reader's rows
/// are separate and a failure names its library.
fn write_library(sql: &mut String, user: i32, rng: &mut StdRng) {
    let base = user * 1000;
    let _ = writeln!(
        sql,
        "INSERT INTO users (id, username, created_at) VALUES ({user}, 'reader-{user}', NOW());"
    );
    let (mut issues, mut next) = (vec![], base);
    let series = rng.random_range(0..8);
    for n in 0..series {
        let thread = base + n;
        let status = ["active", "active", "active", "active", "completed", "excluded"]
            [rng.random_range(0..6)];
        let _ = writeln!(
            sql,
            "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
             VALUES ({thread}, {user}, 'Series {n}', 0, {}, '{status}', NOW());",
            rng.random_range(0..6)
        );
        if rng.random_bool(0.4) {
            let _ = writeln!(
                sql,
                "INSERT INTO thread_external_series_mappings
                   (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
                 VALUES ({thread}, {}, 'confirmed', 'test', NOW(), NOW());",
                [1, 2, 3, 4, 5, 7][rng.random_range(0..6)]
            );
        }
        // Positions deliberately disagree with id order and leave gaps.
        let mut positions: Vec<i32> = (1..=rng.random_range(0..6)).map(|p| p * 3).collect();
        positions.shuffle(rng);
        let read_share = [0.0, 0.3, 0.7, 1.0][rng.random_range(0..4)];
        for position in positions {
            let id = next;
            next += 1;
            // A few issues stay unread whatever the share. The draw order keeps
            // the seeded libraries covering every shape asserted below.
            let status = if !rng.random_bool(0.02) && rng.random_bool(read_share) {
                "read"
            } else {
                "unread"
            };
            let date = match rng.random_range(0..10) {
                0 => "(NOW() + INTERVAL '40 days')::date",
                1 => "(NOW() - INTERVAL '40 days')::date",
                _ => "NULL",
            };
            let _ = writeln!(
                sql,
                "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position, on_sale_date)
                 VALUES ({id}, {thread}, '{position}', '{status}', NOW(), {position}, {date});"
            );
            // Provider evidence: future, past, malformed and offset dates, and
            // a volume id that an exclusion may name.
            if rng.random_bool(0.2) {
                let _ = writeln!(
                    sql,
                    "INSERT INTO issue_external_identity_mappings
                       (issue_id, external_identity_id, status, evidence_source, created_at, updated_at)
                     VALUES ({id}, {}, 'confirmed', 'test', NOW(), NOW());",
                    rng.random_range(21..26)
                );
            }
            issues.push(id);
        }
    }
    if issues.is_empty() {
        return;
    }
    let pick = |rng: &mut StdRng| issues[rng.random_range(0..issues.len())];
    // A third of the libraries have no links at all, so trimming is exercised.
    let mut lists = 0;
    if rng.random_bool(0.67) {
        lists = rng.random_range(0..4);
        for n in 0..lists {
            let list = base + n;
            let mode = ["strict", "strict", "loose", "unordered"][rng.random_range(0..4)];
            let _ = writeln!(
                sql,
                "INSERT INTO custom_cbl_lists (id, user_id, name, created_at, updated_at, mode)
                 VALUES ({list}, {user}, 'List {n}', NOW(), NOW(), '{mode}');"
            );
            let mut members = issues.clone();
            members.shuffle(rng);
            members.truncate(rng.random_range(0..7));
            for (position, issue) in members.into_iter().enumerate() {
                let gate = ["none", "none", "none", "hold", "after_previous"][rng.random_range(0..5)];
                let _ = writeln!(
                    sql,
                    "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at, gate, skipped)
                     VALUES ({list}, {issue}, {}, NOW(), '{gate}', {});",
                    position + 1,
                    rng.random_bool(0.15)
                );
            }
            if rng.random_bool(0.3) {
                let _ = writeln!(
                    sql,
                    "INSERT INTO custom_cbl_overlap_decisions
                       (user_id, list_id, continuing_external_identity_id, waiting_external_identity_id, created_at, updated_at)
                     VALUES ({user}, {list}, {}, {}, NOW(), NOW());",
                    rng.random_range(1..3),
                    rng.random_range(3..5)
                );
            }
        }
        for _ in 0..rng.random_range(0..4) {
            let (source, target) = (pick(rng), pick(rng));
            if source == target {
                continue;
            }
            let (origin, note) = [
                ("'reader'", "NULL"),
                ("NULL", "NULL"),
                ("NULL", "'cbl-order:1'"),
                ("'converted'", "NULL"),
            ][rng.random_range(0..4)];
            let _ = writeln!(
                sql,
                "INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin, note, classification, provenance)
                 VALUES (NOW(), {source}, {target}, {origin}, {note}, 'A', 'test') ON CONFLICT DO NOTHING;"
            );
        }
    }
    if rng.random_bool(0.4) {
        let (provider, volume) = EXCLUDED_SPELLINGS[rng.random_range(0..EXCLUDED_SPELLINGS.len())];
        let _ = writeln!(
            sql,
            "INSERT INTO collection_exclusions (user_id, provider, external_volume_id, created_at)
             VALUES ({user}, '{provider}', '{volume}', NOW());"
        );
    }
    if rng.random_bool(0.2) {
        let _ = writeln!(
            sql,
            "INSERT INTO collection_exclusions (user_id, issue_id, created_at)
             VALUES ({user}, {}, NOW());",
            pick(rng)
        );
    }
    if rng.random_bool(0.2) {
        let _ = writeln!(
            sql,
            "INSERT INTO collection_exclusions (user_id, thread_id, created_at)
             SELECT {user}, thread_id, NOW() FROM issues WHERE id = {};",
            pick(rng)
        );
    }
    if rng.random_bool(0.3) {
        for (kind, target) in [
            ("Issue", pick(rng)),
            ("Thread", base + rng.random_range(0..4)),
            ("ReadingList", base + rng.random_range(0..3)),
        ] {
            // Deleting a series or list leaves its legacy assignment behind, but a
            // new one for a missing row is refused. Assign to a short-lived target
            // so the library still holds those orphans.
            let gone = match kind {
                "Thread" if target >= base + series => Some((
                    "threads",
                    format!(
                        "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
                         VALUES ({target}, {user}, 'Gone', 0, 0, 'completed', NOW());"
                    ),
                )),
                "ReadingList" if target >= base + lists => Some((
                    "custom_cbl_lists",
                    format!(
                        "INSERT INTO custom_cbl_lists (id, user_id, name, created_at, updated_at, mode)
                         VALUES ({target}, {user}, 'Gone', NOW(), NOW(), 'loose');"
                    ),
                )),
                _ => None,
            };
            if let Some((_, create)) = &gone {
                let _ = writeln!(sql, "{create}");
            }
            let _ = writeln!(
                sql,
                "INSERT INTO tag_assignments (tag_id, target_type, target_id, created_at)
                 VALUES ({}, '{kind}', {target}, NOW());",
                rng.random_range(1..3)
            );
            if let Some((table, _)) = gone {
                let _ = writeln!(sql, "DELETE FROM {table} WHERE id = {target};");
            }
        }
        let (mode, include, exclude) = [
            ("any", &[1i32][..], &[][..]),
            ("all", &[1, 2][..], &[][..]),
            ("any", &[][..], &[2][..]),
            ("all", &[1][..], &[2][..]),
        ][rng.random_range(0..4)];
        let _ = writeln!(
            sql,
            "INSERT INTO roll_tag_filters (user_id, include_mode, updated_at)
             VALUES ({user}, '{mode}', NOW());"
        );
        for tag in include {
            let _ = writeln!(
                sql,
                "INSERT INTO roll_tag_filter_tags (user_id, tag_id, mode) VALUES ({user}, {tag}, 'include');"
            );
        }
        for tag in exclude {
            let _ = writeln!(
                sql,
                "INSERT INTO roll_tag_filter_tags (user_id, tag_id, mode) VALUES ({user}, {tag}, 'exclude');"
            );
        }
    }
    // An entry whose issue was merged away is an unresolved reference.
    if rng.random_bool(0.05) && issues.len() > 1 {
        let _ = writeln!(
            sql,
            "UPDATE issues SET merged_into_issue_id = {} WHERE id = {};",
            issues[0], issues[1]
        );
    }
}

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
        (21, "json_build_object('store_date', to_char(NOW() + INTERVAL '30 days', 'YYYY-MM-DD'))"),
        (22, "json_build_object('store_date', to_char(NOW() - INTERVAL '30 days', 'YYYY-MM-DD'))"),
        (23, "json_build_object('store_date', '2026-99-99', 'volume_id', '4050-0100')"),
        (24, "json_build_object('volume', json_build_object('id', 200))"),
        (25, "json_build_object('store_date', to_char(NOW() + INTERVAL '30 days', 'YYYY-MM-DD') || 'T23:30:00-05:00')"),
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
        assert_eq!(queue_facts::gates(&compact), queue_facts::gates(&full), "library {user}");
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
        "Ready", "NoSeries", "AllBlocked", "AllCompleted", "AllOutOfPool", "AllFilteredOut", "ok",
        "cycle", "refused", "future release", "blocked",
        "own series order", "explained available", "explained blocked", "explained complete",
        "explained strict_order", "explained hold", "explained after_previous",
        "explained prerequisite", "explained reading_cycle", "explained release_date",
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
            INSERT INTO tag_assignments (tag_id, target_type, target_id, created_at)
            SELECT t, 'Thread', u, NOW() FROM generate_series(1, 2) u, generate_series(1, 2) t;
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
