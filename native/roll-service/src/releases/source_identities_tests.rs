use crate::releases::source_identities::{list_recorded_sources, SourceIdentityQuery};
use super::*;
use crate::test_support;
use chrono::{Duration, SecondsFormat, Utc};

async fn fixture() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

#[tokio::test]
async fn recorded_sources_include_hidden_rows_inside_the_bounded_window() {
    let (state, _guard) = fixture().await;
    let connection = db::checkout(&state).await.expect("fixture connection");
    connection
        .batch_execute(
            "INSERT INTO releases
                 (source_repository, source_pr_number, source_merge_sha, released_at,
                  category, title, summary, visibility, status, sort_order,
                  provenance_json, created_at, updated_at)
             VALUES
                 ('JoshCLWren/comic-pile', 10, repeat('a', 40), NOW(),
                  'What''s New', 'Internal note', 'A reader-facing summary',
                  'internal', 'published', 0, '{}'::json, NOW(), NOW()),
                 ('JoshCLWren/comic-pile', 11, repeat('b', 40), NOW() - interval '1 hour',
                  'What''s New', 'Public note', 'A reader-facing summary',
                  'public', 'published', 0, '{}'::json, NOW(), NOW()),
                 ('JoshCLWren/comic-pile', 12, repeat('c', 40), NOW() - interval '2 hours',
                  'What''s New', 'Retracted note', 'A reader-facing summary',
                  'public', 'retracted', 0, '{}'::json, NOW(), NOW()),
                 ('JoshCLWren/comic-pile', 13, repeat('d', 40), NOW() - interval '900 hours',
                  'What''s New', 'Old note', 'A reader-facing summary',
                  'public', 'published', 0, '{}'::json, NOW(), NOW()),
                 ('other/repository', 14, repeat('e', 40), NOW(),
                  'What''s New', 'Other repo', 'A reader-facing summary',
                  'public', 'published', 0, '{}'::json, NOW(), NOW())",
        )
        .await
        .expect("seed releases");
    drop(connection);

    let since = (Utc::now() - Duration::hours(24)).to_rfc3339_opts(SecondsFormat::Secs, true);
    let Json(result) = list_recorded_sources(
        State(state.clone()),
        Query(SourceIdentityQuery {
            repository: Some("JoshCLWren/comic-pile".to_string()),
            since: Some(since.clone()),
        }),
    )
    .await
    .expect("recorded sources");

    let mut numbers: Vec<i32> = result
        .identities
        .iter()
        .map(|identity| identity.source_pr_number)
        .collect();
    numbers.sort_unstable();
    assert_eq!(numbers, vec![10, 11, 12]);
    assert_eq!(result.since, since);

    let internal = result
        .identities
        .iter()
        .find(|identity| identity.source_pr_number == 10)
        .expect("internal row identity");
    assert_eq!(internal.source_merge_sha, "a".repeat(40));
}

#[tokio::test]
async fn recorded_sources_reject_invalid_repository_and_window() {
    let (state, _guard) = fixture().await;
    let valid_since = (Utc::now() - Duration::hours(1)).to_rfc3339_opts(SecondsFormat::Secs, true);
    for query in [
        SourceIdentityQuery {
            repository: Some("".to_string()),
            since: Some(valid_since.clone()),
        },
        SourceIdentityQuery {
            repository: Some("JoshCLWren/comic-pile".to_string()),
            since: None,
        },
        SourceIdentityQuery {
            repository: Some("JoshCLWren/comic-pile".to_string()),
            since: Some("not-a-timestamp".to_string()),
        },
        SourceIdentityQuery {
            repository: Some("JoshCLWren/comic-pile".to_string()),
            since: Some(
                (Utc::now() + Duration::hours(1)).to_rfc3339_opts(SecondsFormat::Secs, true),
            ),
        },
        SourceIdentityQuery {
            repository: Some("JoshCLWren/comic-pile".to_string()),
            since: Some(
                (Utc::now() - Duration::hours(721)).to_rfc3339_opts(SecondsFormat::Secs, true),
            ),
        },
    ] {
        let error = list_recorded_sources(State(state.clone()), Query(query))
            .await
            .expect_err("invalid query must fail");
        assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }
}
