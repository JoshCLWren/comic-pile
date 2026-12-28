#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7899: the legacy Roll tag-filter array columns are gone and production
//! SQL reads/writes the join table only.

use comicpile_roll_service::{db, test_support};
use std::path::PathBuf;

#[tokio::test]
async fn legacy_roll_tag_filter_columns_removed() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("guard connection");

    let legacy: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM information_schema.columns
             WHERE table_schema = 'public'
               AND table_name = 'roll_tag_filters'
               AND column_name IN ('include_tag_ids', 'exclude_tag_ids')",
            &[],
        )
        .await
        .expect("column query")
        .get(0);
    assert_eq!(
        legacy, 0,
        "legacy roll_tag_filter array columns must be dropped"
    );

    let join_table: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM information_schema.tables
             WHERE table_schema = 'public' AND table_name = 'roll_tag_filter_tags'",
            &[],
        )
        .await
        .expect("table query")
        .get(0);
    assert_eq!(
        join_table, 1,
        "roll_tag_filter_tags must remain the canonical store"
    );
}

#[test]
fn no_production_sql_references_legacy_roll_tag_filter_columns() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut offenders = Vec::new();
    walk_rs(&src, &mut offenders);
    assert!(
        offenders.is_empty(),
        "production SQL still references dropped roll_tag_filters columns:\n{}",
        offenders.join("\n")
    );
}

fn walk_rs(dir: &std::path::Path, offenders: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("read src dir") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if path.is_dir() {
            walk_rs(&path, offenders);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for (line_no, line) in text.lines().enumerate() {
            if !line.contains("include_tag_ids") && !line.contains("exclude_tag_ids") {
                continue;
            }
            // API/wire Rust struct fields keep their names; only SQL column
            // reads/writes against roll_tag_filters are forbidden.
            let upper = line.to_ascii_uppercase();
            let sql_like = [
                "SELECT",
                "INSERT",
                "UPDATE",
                "DELETE",
                "SET ",
                "WHERE",
                "ARRAY[",
                "RETURNING",
            ]
            .iter()
            .any(|kw| upper.contains(kw));
            let mentions_table = line.contains("roll_tag_filters");
            if sql_like && mentions_table {
                offenders.push(format!(
                    "{}:{}: {}",
                    path.display(),
                    line_no + 1,
                    line.trim()
                ));
            }
        }
    }
}
