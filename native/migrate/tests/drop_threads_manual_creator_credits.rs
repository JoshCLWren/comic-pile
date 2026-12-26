#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7776: drop `threads.manual_creator_credits` after the typed-table cutover.
//!
//! The guard proves no code references the legacy column. The migration test
//! proves the column, trigger and sync functions are removed while typed
//! manual credits still read back.

#[allow(dead_code)]
#[path = "support/comicvine.rs"]
mod comicvine;

use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

#[test]
fn no_code_references_legacy_manual_creator_credits_column() {
    let root = repo_root();
    let roots = [
        root.join("native/roll-service/src"),
        root.join("native/roll-service/tests"),
        root.join("native/migrate/tests"),
        root.join("frontend/src"),
        root.join("scripts"),
    ];
    let needle = ["threads", ".manual_creator_credits"].concat();
    let mut found = Vec::new();
    for dir in roots {
        if !dir.exists() {
            continue;
        }
        let mut stack = vec![dir];
        while let Some(path) = stack.pop() {
            for entry in std::fs::read_dir(&path).unwrap() {
                let entry = entry.unwrap();
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.file_name().and_then(|name| name.to_str())
                    == Some("drop_threads_manual_creator_credits.rs")
                {
                    continue;
                }
                let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
                    continue;
                };
                if !matches!(ext, "rs" | "ts" | "tsx" | "js" | "mjs" | "sql" | "py") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                for (line, source_line) in text.lines().enumerate() {
                    if source_line.contains(&needle) {
                        found.push(format!("{}:{}: {}", path.display(), line + 1, source_line));
                    }
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "legacy {needle} references remain:\n{}",
        found.join("\n")
    );
}

#[tokio::test]
async fn drop_migration_removes_column_trigger_and_functions() {
    let db = comicvine::Scratch::create_migrated().await;
    let client = db.client().await;

    let column_count: i64 = client
        .query_one(
            "SELECT count(*) FROM information_schema.columns
             WHERE table_schema = 'public' AND table_name = 'threads'
               AND column_name = 'manual_creator_credits'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(column_count, 0, "legacy JSON column must be dropped");

    let trigger_count: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_trigger
             WHERE tgname = 'tr_threads_manual_creator_credits'
               AND tgrelid = 'public.threads'::regclass
               AND NOT tgisinternal",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(trigger_count, 0, "dual-write trigger must be dropped");

    let sync_exists: bool = client
        .query_one(
            "SELECT to_regprocedure('public.thread_manual_credits_sync(integer, json)') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(!sync_exists, "sync function must be dropped");

    let trigger_fn_exists: bool = client
        .query_one(
            "SELECT to_regprocedure('public.threads_manual_creator_credits_trigger()') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(!trigger_fn_exists, "trigger function must be dropped");

    let parse_exists: bool = client
        .query_one(
            "SELECT to_regprocedure('public.thread_manual_credits_parse(json)') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(!parse_exists, "parse function must be dropped");

    // Typed table still answers reads after the drop.
    client
        .batch_execute(
            "INSERT INTO public.users (id, username, created_at, is_admin)
             VALUES (977601, 'mc-drop', now(), false);
             INSERT INTO public.threads (id, user_id, title, format, issues_remaining,
                 queue_position, status, is_test, is_blocked)
             VALUES (977601, 977601, 'Drop proof', 'Comic', 1, 1, 'active', false, false);
             INSERT INTO public.thread_manual_credits
                 (thread_id, name, role, person_comicvine_id, \"position\")
             VALUES (977601, 'Jane Doe', 'Writer', NULL, 0);",
        )
        .await
        .unwrap();
    let rebuilt: serde_json::Value = client
        .query_one(
            "SELECT public.thread_manual_credits_json(977601)::text",
            &[],
        )
        .await
        .unwrap()
        .get::<_, String>(0)
        .parse()
        .unwrap();
    assert_eq!(
        rebuilt,
        serde_json::json!([{"name": "Jane Doe", "roles": ["Writer"]}])
    );
}
