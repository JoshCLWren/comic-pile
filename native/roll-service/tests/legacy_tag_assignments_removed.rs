#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7900: legacy tag_assignments storage is retired after the arc cutover.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

#[tokio::test]
async fn legacy_tag_assignments_table_and_columns_are_absent() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let legacy_table: bool = conn
        .query_one(
            "SELECT EXISTS (
               SELECT 1 FROM information_schema.tables
               WHERE table_schema = 'public' AND table_name = 'tag_assignments'
             )",
            &[],
        )
        .await
        .expect("legacy table probe")
        .get(0);
    assert!(
        !legacy_table,
        "legacy tag_assignments table must be dropped"
    );

    let legacy_columns: i64 = conn
        .query_one(
            "SELECT COUNT(*)
             FROM information_schema.columns
             WHERE table_schema = 'public'
               AND table_name = 'tag_assignments_arc'
               AND column_name IN ('target_type', 'target_id')",
            &[],
        )
        .await
        .expect("legacy column probe")
        .get(0);
    assert_eq!(
        legacy_columns, 0,
        "arc table must not carry legacy target columns"
    );

    let arc_table: bool = conn
        .query_one(
            "SELECT EXISTS (
               SELECT 1 FROM information_schema.tables
               WHERE table_schema = 'public' AND table_name = 'tag_assignments_arc'
             )",
            &[],
        )
        .await
        .expect("arc table probe")
        .get(0);
    assert!(arc_table, "tag_assignments_arc must remain canonical");
}

#[test]
fn production_sql_does_not_reference_legacy_tag_assignments_table() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut offenders = Vec::new();
    collect(&src, &mut offenders);
    assert!(
        offenders.is_empty(),
        "legacy tag_assignments references remain in production SQL:\n{}",
        offenders.join("\n")
    );
}

fn collect(dir: &std::path::Path, offenders: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("read src dir") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if path.is_dir() {
            collect(&path, offenders);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for (idx, line) in text.lines().enumerate() {
            if line.contains("tag_assignments") && !line.contains("tag_assignments_arc") {
                offenders.push(format!("{}:{}", path.display(), idx + 1));
            }
        }
    }
}
