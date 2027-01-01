use super::*;
use crate::test_support;
use serde_json::Value;

fn document() -> serde_json::Value {
    serde_json::to_value(contract_routes().into_openapi()).expect("tag insights OpenAPI")
}

#[test]
fn insights_operation_is_documented_with_its_bounded_query() {
    let document = document();
    let operation = &document["paths"]["/api/v2/tags/{tag_id}/insights"]["get"];
    assert_eq!(operation["operationId"], "get_tag_insights");
    assert_eq!(operation["tags"], serde_json::json!(["tags"]));
    let parameters = operation["parameters"].to_string();
    assert!(parameters.contains("\"name\":\"limit\""), "{parameters}");
    assert!(parameters.contains("\"name\":\"cursor\""), "{parameters}");
    assert!(!parameters.contains("\"name\":\"offset\""), "{parameters}");
    assert_eq!(
        operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/TagInsightsResponse"
    );
}

#[test]
fn paging_is_bounded() {
    assert_eq!(TagInsightsQuery::default().bounded().unwrap(), (50, None));
    let cursor = ComicCursor {
        t: "Saga".into(),
        p: 3,
        i: 77,
    };
    assert_eq!(
        TagInsightsQuery {
            limit: Some(200),
            cursor: Some(cursor.encode()),
        }
        .bounded()
        .unwrap(),
        (200, Some(cursor))
    );
    for query in [
        TagInsightsQuery {
            limit: Some(0),
            cursor: None,
        },
        TagInsightsQuery {
            limit: Some(201),
            cursor: None,
        },
        TagInsightsQuery {
            limit: None,
            cursor: Some("not a cursor".into()),
        },
    ] {
        assert!(query.bounded().is_err(), "{query:?}");
    }
}

/// Seed one reader whose tag covers `comics` rated comics, half of them also
/// tagged through their series, and return the reader and tag ids.
async fn seed_tagged_library(state: &AppState, comics: i32) -> (i32, i32) {
    let conn = db::checkout(state).await.expect("connection");
    conn.batch_execute(&format!(
        "INSERT INTO users (id, username) VALUES (1, 'tag-reader');
         INSERT INTO threads (id, title, issues_remaining, queue_position, status, user_id)
              VALUES (1, 'Tagged series', 1, 1, 'active', 1),
                     (2, 'Other series', 1, 2, 'active', 1);
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
              SELECT n, 1 + n % 2, n::text, 'unread', now(), n
                FROM generate_series(1, {comics}) n;
         INSERT INTO events (user_id, type, timestamp, issue_id, rating)
              SELECT 1, 'rate', now(), n, 4.0 FROM generate_series(1, {comics}) n;
         INSERT INTO tags (id, name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
              VALUES (1, 'physical', 'physical', 'private', 1, '#DC2626', now(), now());
         INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
              SELECT 1, now(), n, NULL, NULL FROM generate_series(1, {comics}) n;
         INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
              VALUES (1, now(), NULL, 1, NULL);"
    ))
    .await
    .expect("seed tagged library");
    // The DML-only test role cannot ANALYZE tables it does not own
    // (PostgreSQL only warns and skips it), so refresh statistics as the
    // schema owner; otherwise the planner choice is left to autovacuum timing.
    let (admin, admin_connection) = tokio_postgres::connect(
        &test_support::process_admin_url(),
        tokio_postgres::NoTls,
    )
    .await
    .expect("admin analyze connection");
    tokio::spawn(async move {
        let _ = admin_connection.await;
    });
    admin
        .batch_execute("ANALYZE threads, issues, events, tag_assignments_arc")
        .await
        .expect("analyze tagged library");
    drop(admin);
    (1, 1)
}

/// Rows a plan node and its children read, kept or not.
fn rows_visited(node: &Value) -> f64 {
    let number = |key: &str| node[key].as_f64().unwrap_or(0.0);
    let own = number("Actual Loops")
        * (number("Actual Rows")
            + number("Rows Removed by Filter")
            + number("Rows Removed by Join Filter")
            + number("Rows Removed by Index Recheck"));
    let children = node["Plans"].as_array().into_iter().flatten();
    own + children.map(rows_visited).sum::<f64>()
}

/// Run `sql` for a tag of `comics` comics and count the rows it visits when the
/// planner has only nested loops, the plan it picks after underestimating.
async fn worst_plan_work(state: &AppState, sql: &str, comics: i32) -> f64 {
    test_support::truncate_application_tables(state).await;
    let (user_id, tag_id) = seed_tagged_library(state, comics).await;
    let mut conn = db::checkout(state).await.expect("connection");
    let tx = conn.transaction().await.expect("transaction");
    tx.batch_execute(
        "SET LOCAL enable_hashjoin = off; SET LOCAL enable_mergejoin = off;
         SET LOCAL enable_seqscan = off; SET LOCAL enable_memoize = off;",
    )
    .await
    .expect("planner settings");
    let sql = sql
        .replace("$1", &user_id.to_string())
        .replace("$2", &tag_id.to_string())
        .replace("$3", &(DEFAULT_LIMIT + 1).to_string())
        .replace("$4::text", "NULL::text")
        .replace("$5::integer", "NULL::integer")
        .replace("$6::integer", "NULL::integer");
    let messages = tx
        .simple_query(&format!("EXPLAIN (ANALYZE, FORMAT JSON) {sql}"))
        .await
        .expect("explain");
    let plan = messages
        .iter()
        .find_map(|message| match message {
            tokio_postgres::SimpleQueryMessage::Row(row) => row.get(0),
            _ => None,
        })
        .expect("plan");
    let plan: Value = serde_json::from_str(plan).expect("plan JSON");
    rows_visited(&plan[0]["Plan"])
}

/// An undone rate event (marked via the typed column) is excluded from the
/// latest-rating aggregate, the same rows the JSON filter once excluded.
#[tokio::test]
async fn undone_rate_event_is_excluded_from_summary() {
    let state = test_support::test_state(1).await.expect("test database");
    let _guard = test_support::reset_for_test(&state).await;
    let (user_id, tag_id) = seed_tagged_library(&state, 3).await;
    let conn = db::checkout(&state).await.expect("connection");
    // A newer rating for issue 1 is undone via the typed column; the
    // effective rating must stay at the pre-undo 4.0, not 1.0.
    conn.execute(
        "INSERT INTO events (user_id, type, timestamp, issue_id, rating, undone_by_snapshot_id)
         VALUES ($1, 'rate', now() + interval '1 second', 1, 1.0, 999)",
        &[&user_id],
    )
    .await
    .expect("insert undone rating");

    let summary = conn
        .query_one(&summary_sql(), &[&user_id, &tag_id])
        .await
        .expect("summary");
    let comic_count: i64 = summary.get(0);
    let rated_comics: i64 = summary.get(3);
    let average: Option<f64> = summary.get(4);
    let minimum: Option<f64> = summary.get(6);
    let maximum: Option<f64> = summary.get(7);
    assert_eq!(comic_count, 3);
    assert_eq!(rated_comics, 3);
    assert_eq!(average, Some(4.0));
    assert_eq!(minimum, Some(4.0));
    assert_eq!(maximum, Some(4.0));
}

/// A tag on 4,106 comics timed out because its work grew with the square of the
/// tag's size. Twice the comics must cost about twice the rows, not four times.
/// Every query the insights read issues is held to that bound: the summary, the
/// comic page and the assignment counts.
#[tokio::test]
async fn work_grows_in_step_with_the_tag_under_the_worst_plan() {
    let state = test_support::test_state(2).await.expect("test database");
    let _guard = test_support::reset_for_test(&state).await;
    for (name, sql) in [
        ("summary", summary_sql()),
        ("page", page_sql()),
        ("assignments", ASSIGNMENTS_SQL.to_string()),
    ] {
        let small = worst_plan_work(&state, &sql, 200).await;
        let large = worst_plan_work(&state, &sql, 400).await;
        assert!(small > 200.0, "{name} must read the tagged comics: {small}");
        assert!(
            large < small * 3.0,
            "{name}: {small} rows for 200 comics but {large} for 400"
        );
    }
}

/// #8294: every statement the insights read issues must stay on an index
/// path with sequential scans off, on a tag covering hundreds of comics.
#[tokio::test]
async fn insights_statements_have_index_paths() {
    let state = test_support::test_state(1).await.expect("test database");
    let _guard = test_support::reset_for_test(&state).await;
    let (user_id, tag_id) = seed_tagged_library(&state, 400).await;
    let mut conn = db::checkout(&state).await.expect("connection");
    let guarded = &["tag_assignments_arc", "issues", "threads", "events"];
    for (name, sql) in [("summary", summary_sql())] {
        test_support::index_path::assert_index_path(
            &mut conn,
            &sql,
            &[&user_id, &tag_id],
            guarded,
        )
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"));
    }
    test_support::index_path::assert_index_path(
        &mut conn,
        ASSIGNMENTS_SQL,
        &[&user_id, &tag_id],
        &["tag_assignments_arc", "issues", "threads", "custom_cbl_lists"],
    )
    .await
    .unwrap_or_else(|error| panic!("assignments: {error}"));
    let fetch = DEFAULT_LIMIT + 1;
    let after_title: Option<&str> = None;
    let after_position: Option<i32> = None;
    let after_id: Option<i32> = None;
    test_support::index_path::assert_index_path(
        &mut conn,
        &page_sql(),
        &[
            &user_id,
            &tag_id,
            &fetch,
            &after_title,
            &after_position,
            &after_id,
        ],
        guarded,
    )
    .await
    .unwrap_or_else(|error| panic!("page: {error}"));
}
