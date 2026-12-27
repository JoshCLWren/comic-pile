//! Production shapes that stopped the 2026-12-21 deploy of the #7646
//! migration (#7670): the JSON value null, elements that predate the effort
//! keys, and candidates whose thread is gone. Each one copies as counted in
//! the migration's NOTICEs; none aborts it.

use super::*;

/// One copied candidate: context, position, thread, weight and the effort fields.
type CandidateRow = (i32, i32, i32, f64, Option<f64>, Option<String>, Option<i32>);

/// Context 764730 holds JSON null, 764731 holds one element without effort
/// keys, and 764732 holds a live candidate after a deleted-thread candidate.
pub(super) async fn seed_prod_shapes(client: &Client) {
    client
        .batch_execute(
            r#"
            INSERT INTO public.users (id, username) VALUES (764700, 'prod-shapes');
            INSERT INTO public.threads
              (id, user_id, title, format, issues_remaining, queue_position, status)
            VALUES (764701, 764700, 'Live', 'Comic', 1, 1, 'active');
            INSERT INTO public.events (id, type, "timestamp", user_id)
            VALUES (764710, 'roll', NOW(), 764700), (764711, 'roll', NOW(), 764700),
                   (764712, 'roll', NOW(), 764700);
            INSERT INTO public.recommendation_contexts
              (id, event_id, created_at, intent, intent_source, candidate_factors)
            VALUES
              (764730, 764710, NOW(), 'balanced', 'default', 'null'::json),
              (764731, 764711, NOW(), 'balanced', 'default',
               '[{"candidate_id": 764701, "factors": ["recent_high_rating"], "weight": 1.0}]'::json),
              (764732, 764712, NOW(), 'balanced', 'default',
               '[{"candidate_id": 764799, "factors": ["gone"], "weight": 3.0},
                 {"candidate_id": 764701, "factors": [], "weight": 2.0,
                  "effort_minutes": 9.5, "effort_band": "light",
                  "effort_source": "era_prior", "effort_confidence": 0.25,
                  "effort_sample_count": 1}]'::json);
            "#,
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn production_shapes_copy_as_counted_instead_of_aborting() {
    let migrations = real_migrations();
    let version = target_version(&migrations);
    let prior = refinery_migrations(&migrations, version - 1);
    let normalized = refinery_migrations(&migrations, version);

    let db = Scratch::create().await;
    let mut client = db.client().await;
    run_migrations(&mut client, &prior).await;
    client.batch_execute("RESET ALL").await.unwrap();
    seed_prod_shapes(&client).await;
    run_migrations(&mut client, &normalized).await;

    let rows: Vec<CandidateRow> = client
        .query(
            "SELECT context_id, position, candidate_id, weight, effort_minutes, \
                    effort_band, effort_sample_count \
             FROM public.recommendation_candidates ORDER BY context_id, position",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| {
            (
                row.get(0),
                row.get(1),
                row.get(2),
                row.get(3),
                row.get(4),
                row.get(5),
                row.get(6),
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![
            (764731, 0, 764701, 1.0, None, None, None),
            (
                764732,
                1,
                764701,
                2.0,
                Some(9.5),
                Some("light".to_string()),
                Some(1)
            ),
        ],
        "JSON null copies nothing, missing effort keys copy as NULL, and the \
         deleted-thread candidate is skipped while its neighbour keeps position 1"
    );

    let factors: Vec<(i32, i32, i32, String)> = client
        .query(
            "SELECT context_id, position, factor_position, factor \
             FROM public.recommendation_candidate_factors ORDER BY 1, 2, 3",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    assert_eq!(
        factors,
        vec![(764731, 0, 0, "recent_high_rating".to_string())],
        "the deleted-thread candidate's factors are not copied either"
    );

    drop(client);
    db.drop_database().await;
}
