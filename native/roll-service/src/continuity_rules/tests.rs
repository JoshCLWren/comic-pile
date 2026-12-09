    use super::*;
    use crate::{db, test_support};
    use std::sync::Arc;

    async fn database_fixture() -> (
        Arc<AppState>,
        AuthenticatedUser,
        tokio::sync::MutexGuard<'static, ()>,
    ) {
        let state = test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let guard = test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (1001, 'continuity-rules-test');
                 INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status)
                 VALUES (2001, 1001, 'Continuity test', 2, 1, 'active');
                 INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
                 VALUES
                   (3001, 2001, '1', 'unread', NOW(), 1),
                   (3002, 2001, '2', 'unread', NOW(), 2);",
            )
            .await
            .expect("seed continuity rules fixture");
        drop(connection);
        (state, AuthenticatedUser::for_test(1001), guard)
    }

    fn request(satisfaction_type: &str) -> ContinuityRuleRequest {
        ContinuityRuleRequest {
            source_type: "issue".to_string(),
            source_id: 10,
            target_type: "issue".to_string(),
            target_id: 20,
            satisfaction_type: satisfaction_type.to_string(),
            checkpoint_issue_id: None,
            convergence_targets: Vec::new(),
            selected_member_issue_ids: Vec::new(),
            note: None,
        }
    }

    #[tokio::test]
    async fn create_writes_continuity_rule_to_disposable_postgres() {
        let (state, user, _guard) = database_fixture().await;
        let (status, Json(response)) = create(
            State(state),
            user,
            Json(ContinuityRuleRequest {
                source_id: 3001,
                target_id: 3002,
                ..request("item_read")
            }),
        )
        .await
        .expect("create continuity rule");

        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(response.user_id, user.id());
        assert_eq!(response.source_id, 3001);
        assert_eq!(response.target_id, 3002);
    }

    #[tokio::test]
    async fn update_writes_continuity_rule_to_disposable_postgres() {
        let (state, user, _guard) = database_fixture().await;
        let (_, Json(created)) = create(
            State(state.clone()),
            user,
            Json(ContinuityRuleRequest {
                source_id: 3001,
                target_id: 3002,
                ..request("item_read")
            }),
        )
        .await
        .expect("create continuity rule");

        let Json(updated) = update(
            State(state),
            user,
            Path(created.id),
            Json(ContinuityRuleRequest {
                source_id: 3002,
                target_id: 3001,
                note: Some("updated".to_string()),
                ..request("item_read")
            }),
        )
        .await
        .expect("update continuity rule");

        assert_eq!(updated.id, created.id);
        assert_eq!(updated.source_id, 3002);
        assert_eq!(updated.target_id, 3001);
        assert_eq!(updated.note.as_deref(), Some("updated"));
    }

    #[tokio::test]
    async fn delete_removes_continuity_rule_from_disposable_postgres() {
        let (state, user, _guard) = database_fixture().await;
        let (_, Json(created)) = create(
            State(state.clone()),
            user,
            Json(ContinuityRuleRequest {
                source_id: 3001,
                target_id: 3002,
                ..request("item_read")
            }),
        )
        .await
        .expect("create continuity rule");

        let response = delete(State(state.clone()), user, Path(created.id))
            .await
            .expect("delete continuity rule");
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        let connection = db::checkout(&state).await.expect("verify connection");
        let remaining: i64 = connection
            .query_one(
                "SELECT count(*) FROM continuity_rules WHERE id = $1",
                &[&created.id],
            )
            .await
            .expect("verify rule deletion")
            .get(0);
        assert_eq!(remaining, 0);
    }

    async fn dependency_rows(
        conn: &tokio_postgres::Client,
    ) -> Vec<(i32, i32, i32, Option<String>)> {
        conn.query(
            "SELECT id, source_issue_id, target_issue_id, note
             FROM dependencies ORDER BY id",
            &[],
        )
        .await
        .expect("dependency rows")
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect()
    }

    #[tokio::test]
    async fn continuity_rule_writes_leave_dependencies_untouched() {
        let (state, user, _guard) = database_fixture().await;
        let connection = db::checkout(&state).await.expect("seed connection");
        // Preserve a legacy generated row across create, update and delete:
        // the rule API no longer compiles or retires dependency edges.
        connection
            .execute(
                "INSERT INTO dependencies (source_issue_id, target_issue_id, note, created_at)
                 VALUES (3001, 3002, 'canonical:rule:424242', NOW())",
                &[],
            )
            .await
            .expect("seed legacy dependency");
        let before = dependency_rows(&connection).await;
        drop(connection);

        let (_, Json(created)) = create(
            State(state.clone()),
            user,
            Json(ContinuityRuleRequest {
                source_id: 3001,
                target_id: 3002,
                ..request("item_read")
            }),
        )
        .await
        .expect("create continuity rule");
        let connection = db::checkout(&state).await.expect("verify create");
        assert_eq!(
            dependency_rows(&connection).await,
            before,
            "creating a continuity rule must not insert or upsert dependencies"
        );
        drop(connection);

        let Json(_updated) = update(
            State(state.clone()),
            user,
            Path(created.id),
            Json(ContinuityRuleRequest {
                source_id: 3002,
                target_id: 3001,
                note: Some("updated".to_string()),
                ..request("item_read")
            }),
        )
        .await
        .expect("update continuity rule");
        let connection = db::checkout(&state).await.expect("verify update");
        assert_eq!(
            dependency_rows(&connection).await,
            before,
            "updating a continuity rule must not insert, upsert or retire dependencies"
        );
        drop(connection);

        let response = delete(State(state.clone()), user, Path(created.id))
            .await
            .expect("delete continuity rule");
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let connection = db::checkout(&state).await.expect("verify delete");
        assert_eq!(
            dependency_rows(&connection).await,
            before,
            "deleting a continuity rule must not retire dependencies"
        );
    }

    #[test]
    fn canonical_edge_pairs_match_python_compiler_shapes() {
        let mut checkpoint = request("checkpoint");
        checkpoint.checkpoint_issue_id = Some(30);
        assert_eq!(edge_pairs(&checkpoint), vec![(30, 20)]);

        let mut converged = request("converged");
        converged.convergence_targets = vec![
            ConvergenceTarget {
                node_type: "issue".to_string(),
                id: 30,
            },
            ConvergenceTarget {
                node_type: "issue".to_string(),
                id: 20,
            },
        ];
        assert_eq!(edge_pairs(&converged), vec![(30, 20)]);
    }

    #[test]
    fn non_compilable_rule_shapes_are_rejected_before_database_writes() {
        let mut member_rule = request("selected_members_read");
        member_rule.selected_member_issue_ids = vec![30];
        assert!(require_compilable(&member_rule).is_err());

        let mut crossover_rule = request("item_read");
        crossover_rule.target_type = "crossover".to_string();
        assert!(require_compilable(&crossover_rule).is_err());
    }

    #[test]
    fn request_normalization_matches_pydantic_deduplication() {
        let mut input = request("selected_members_read");
        input.selected_member_issue_ids = vec![30, 30, 20];
        input.convergence_targets = vec![
            ConvergenceTarget {
                node_type: "issue".to_string(),
                id: 30,
            },
            ConvergenceTarget {
                node_type: "issue".to_string(),
                id: 30,
            },
        ];
        normalize_request(&mut input);
        assert_eq!(input.selected_member_issue_ids, vec![20, 30]);
        assert_eq!(input.convergence_targets.len(), 1);
    }
