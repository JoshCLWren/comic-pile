//! Handler tests for reader dependencies, moved out of `dependencies.rs` (#6762).

use super::*;

fn request(
    source_type: &str,
    source_id: i32,
    target_type: &str,
    target_id: i32,
) -> DependencyCreateRequest {
    DependencyCreateRequest {
        source_type: source_type.into(),
        source_id,
        target_type: target_type.into(),
        target_id,
    }
}

#[test]
fn create_validation_mirrors_python_semantics() {
    assert_eq!(
        validate_create_request(&request("issue", 10, "issue", 20)).unwrap(),
        (10, 20)
    );
    let mixed = validate_create_request(&request("issue", 10, "thread", 20)).unwrap_err();
    assert_eq!(mixed.status(), StatusCode::BAD_REQUEST);
    assert!(mixed.detail().contains("Mixed thread/issue"));
    let thread = validate_create_request(&request("thread", 1, "thread", 2)).unwrap_err();
    assert_eq!(thread.status(), StatusCode::BAD_REQUEST);
    assert!(thread.detail().contains("no longer supported"));
    let self_edge = validate_create_request(&request("issue", 10, "issue", 10)).unwrap_err();
    assert_eq!(self_edge.status(), StatusCode::BAD_REQUEST);
    assert_eq!(self_edge.detail(), "Cannot create dependency on self");
    let unknown = validate_create_request(&request("volume", 10, "issue", 20)).unwrap_err();
    assert_eq!(unknown.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn create_dependency_persists_reader_edge_through_handler() {
    let Some(state) = crate::test_support::test_state(2).await else {
        return;
    };
    let _db_guard = crate::test_support::reset_for_test(&state).await;
    let conn = state
        .pool
        .get()
        .await
        .expect("disposable Postgres connection");
    conn.batch_execute(
        "INSERT INTO users (id, username) VALUES (1,'dependency-handler-owner');
         INSERT INTO threads (id,title,issues_remaining,queue_position,status,user_id,created_at)
         VALUES (11,'Alpha',0,1,'active',1,NOW()),(12,'Beta',0,2,'active',1,NOW());
         INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
         VALUES (101,11,'1','unread',NOW(),1),(102,11,'2','unread',NOW(),2),
                (201,12,'1','unread',NOW(),1),(202,12,'2','unread',NOW(),2);",
    )
    .await
    .expect("canonical dependency fixtures");
    drop(conn);
    let user = crate::auth::AuthenticatedUser::for_test(1);
    let (status, created) = create_dependency(
        State(state.clone()),
        user,
        Json(request("issue", 101, "issue", 201)),
    )
    .await
    .expect("benign dependency creates");
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created.0.source_label.as_deref(), Some("Alpha #1"));
    assert_eq!(created.0.target_label.as_deref(), Some("Beta #1"));
    let conn = crate::db::checkout(&state).await.unwrap();
    let origin: Option<String> = conn
        .query_one(
            "SELECT origin FROM dependencies WHERE id=$1",
            &[&created.0.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(origin.as_deref(), Some("reader"));
    drop(conn);
    let deleted = delete_dependency(
        State(state.clone()),
        user,
        axum::extract::Path(created.0.id),
    )
    .await
    .expect("owner delete succeeds");
    assert_eq!(deleted.0.message, "Dependency deleted");
}

#[test]
fn labels_and_ahead_warning_name_actual_issues() {
    assert_eq!(issue_label("B.P.R.D.", "142"), "B.P.R.D. #142");
    assert!(ahead_warning("140", 5, "139", 4).unwrap().contains("#140"));
    assert!(ahead_warning("140", 5, "139", 4)
        .unwrap()
        .contains("1 issue"));
    assert!(ahead_warning("141", 6, "139", 4)
        .unwrap()
        .contains("2 issues"));
    assert!(ahead_warning("139", 4, "139", 4).is_none());
    assert!(ahead_warning("138", 3, "139", 4).is_none());
}

#[test]
fn thread_dependencies_wire_matches_python_shape() {
    let entry = DependencyResponse {
        id: 11,
        source_issue_id: Some(101),
        target_issue_id: Some(201),
        source_thread_id: Some(11),
        target_thread_id: Some(12),
        is_issue_level: true,
        created_at: "2026-11-08 20:19:24.123456".into(),
        note: Some("Note visible in list".into()),
        source_label: Some("Alpha #1".into()),
        target_label: Some("Beta #1".into()),
        source_issue_thread_id: Some(11),
        target_issue_thread_id: Some(12),
        warning: None,
    };
    let value = serde_json::to_value(ThreadDependenciesResponse {
        blocking: vec![entry.clone()],
        blocked_by: vec![],
    })
    .expect("serializable thread dependencies");
    assert!(value["blocking"].is_array());
    assert!(value["blocked_by"].is_array());
    assert_eq!(value["blocking"][0]["source_label"], "Alpha #1");
    assert_eq!(value["blocking"][0]["note"], "Note visible in list");
    assert_eq!(value["blocking"][0]["is_issue_level"], true);
    assert_eq!(value["blocked_by"].as_array().expect("array").len(), 0);
}

#[test]
fn thread_dependencies_sql_preserves_python_parity() {
    assert!(THREAD_OWNED_SQL.contains("t.user_id = $2"));
    for sql in [THREAD_BLOCKING_SQL, THREAD_BLOCKED_BY_SQL] {
        assert!(sql.contains("ORDER BY d.id"), "bounded ordering");
        assert!(sql.contains("st.user_id = $2"), "source owner scope");
        assert!(sql.contains("tt.user_id = $2"), "target owner scope");
        assert!(sql.contains("JOIN issues si"), "source joins");
        assert!(sql.contains("JOIN threads st"), "source thread join");
    }
    assert!(THREAD_BLOCKING_SQL.contains("si.thread_id = $1"));
    assert!(THREAD_BLOCKED_BY_SQL.contains("ti.thread_id = $1"));
    assert!(!THREAD_BLOCKING_SQL.contains(';'));
    assert!(!THREAD_BLOCKED_BY_SQL.contains(';'));
}

#[tokio::test]
async fn thread_dependencies_handler_separates_blocking_and_blocked_by() {
    let Some(state) = crate::test_support::test_state(2).await else {
        return;
    };
    let _db_guard = crate::test_support::reset_for_test(&state).await;
    let conn = state
        .pool
        .get()
        .await
        .expect("disposable Postgres connection");
    conn.batch_execute(
        "INSERT INTO users (id, username) VALUES (1,'thread-deps-owner');
         INSERT INTO threads (id,title,issues_remaining,queue_position,status,user_id,created_at)
         VALUES (21,'Alpha',0,1,'active',1,NOW()),(22,'Beta',0,2,'active',1,NOW());
         INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
         VALUES (301,21,'1','unread',NOW(),1),(401,22,'1','unread',NOW(),1);
         INSERT INTO dependencies (source_issue_id,target_issue_id,origin,classification,note,created_at)
         VALUES (301,401,'reader','A',NULL,TIMESTAMPTZ '2026-11-10 12:00:00.123000+00');",
    )
    .await
    .expect("thread dependency fixtures");
    drop(conn);
    let user = crate::auth::AuthenticatedUser::for_test(1);
    let alpha = get_thread_dependencies(State(state.clone()), user, axum::extract::Path(21))
        .await
        .expect("alpha thread dependencies");
    assert_eq!(alpha.0.blocking.len(), 1);
    assert_eq!(alpha.0.blocked_by.len(), 0);
    assert_eq!(alpha.0.blocking[0].target_label.as_deref(), Some("Beta #1"));
    let response_json = serde_json::to_value(&alpha.0).expect("serialize dependency response");
    assert_eq!(
        response_json["blocking"][0]["created_at"],
        "2026-11-10T12:00:00.123000Z"
    );
    let beta = get_thread_dependencies(State(state.clone()), user, axum::extract::Path(22))
        .await
        .expect("beta thread dependencies");
    assert_eq!(beta.0.blocking.len(), 0);
    assert_eq!(beta.0.blocked_by.len(), 1);
    assert_eq!(
        beta.0.blocked_by[0].source_label.as_deref(),
        Some("Alpha #1")
    );
    let missing = get_thread_dependencies(State(state.clone()), user, axum::extract::Path(999))
        .await
        .expect_err("missing thread is 404");
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    assert_eq!(missing.detail(), "Thread 999 not found");
}

#[test]
fn thread_dependency_timestamp_without_fraction_matches_python_json() {
    let created_at = DateTime::parse_from_rfc3339("2026-11-10T12:00:00Z")
        .expect("timestamp")
        .with_timezone(&Utc);
    assert_eq!(
        format_dependency_created_at(created_at),
        "2026-11-10T12:00:00Z"
    );
}
