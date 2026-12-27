use rand::{RngExt, rngs::StdRng, seq::SliceRandom};
use std::fmt::Write;

use super::EXCLUDED_SPELLINGS;

/// Write one random library. Ids are `user * 1000 + n`, so each reader's rows
/// are separate and a failure names its library.
pub(super) fn write_library(sql: &mut String, user: i32, rng: &mut StdRng) {
    let base = user * 1000;
    let _ = writeln!(
        sql,
        "INSERT INTO users (id, username, created_at) VALUES ({user}, 'reader-{user}', NOW());"
    );
    let (mut issues, mut next) = (vec![], base);
    let series = rng.random_range(0..8);
    for n in 0..series {
        let thread = base + n;
        let status = [
            "active",
            "active",
            "active",
            "active",
            "completed",
            "excluded",
        ][rng.random_range(0..6)];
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
                let gate =
                    ["none", "none", "none", "hold", "after_previous"][rng.random_range(0..5)];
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
            let (issue_id, thread_id, list_id) = match kind {
                "Issue" => (target.to_string(), "NULL".to_string(), "NULL".to_string()),
                "Thread" => ("NULL".to_string(), target.to_string(), "NULL".to_string()),
                "ReadingList" => ("NULL".to_string(), "NULL".to_string(), target.to_string()),
                _ => ("NULL".to_string(), "NULL".to_string(), "NULL".to_string()),
            };
            let _ = writeln!(
                sql,
                "INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
                 VALUES ({}, NOW(), {issue_id}, {thread_id}, {list_id});",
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
