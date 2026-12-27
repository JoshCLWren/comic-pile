//! The #7660 drop step: it removes
//! `recommendation_contexts.candidate_factors` only when the typed tables
//! still hold everything the JSON held.

use super::prod_shapes::seed_prod_shapes;
use super::*;

fn drop_version(migrations: &[(i32, String, String)]) -> i32 {
    migrations
        .iter()
        .find(|(_, name, _)| name.ends_with("__drop_recommendation_candidate_factors"))
        .map(|(version, _, _)| *version)
        .expect("the #7660 candidate_factors drop migration exists")
}

async fn column_exists(client: &Client) -> bool {
    client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns
                            WHERE table_schema = 'public'
                              AND table_name = 'recommendation_contexts'
                              AND column_name = 'candidate_factors')",
            &[],
        )
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn drop_removes_the_column_for_valid_and_production_shapes() {
    let migrations = real_migrations();
    let prior = refinery_migrations(&migrations, target_version(&migrations) - 1);
    let dropped = refinery_migrations(&migrations, drop_version(&migrations));

    let db = Scratch::create().await;
    let mut client = db.client().await;
    run_migrations(&mut client, &prior).await;
    client.batch_execute("RESET ALL").await.unwrap();
    seed_valid_contexts(&client).await;
    seed_prod_shapes(&client).await;
    run_migrations(&mut client, &dropped).await;

    assert!(!column_exists(&client).await, "the JSON column is gone");
    assert_eq!(count(&client, "recommendation_candidates").await, 5);
    assert_eq!(count(&client, "recommendation_candidate_factors").await, 5);

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn drop_refuses_when_a_typed_row_is_missing() {
    let migrations = real_migrations();
    let version = target_version(&migrations);
    let prior = refinery_migrations(&migrations, version - 1);
    let normalized = refinery_migrations(&migrations, version);
    let dropped = refinery_migrations(&migrations, drop_version(&migrations));

    let db = Scratch::create().await;
    let mut client = db.client().await;
    run_migrations(&mut client, &prior).await;
    client.batch_execute("RESET ALL").await.unwrap();
    seed_valid_contexts(&client).await;
    run_migrations(&mut client, &normalized).await;
    client
        .execute(
            "DELETE FROM public.recommendation_candidate_factors
             WHERE context_id = 764623",
            &[],
        )
        .await
        .unwrap();

    let mut runner = refinery::Runner::new(&dropped);
    runner.set_migration_table_name("public.refinery_schema_history");
    let error = runner.run_async(&mut client).await.unwrap_err();
    assert_eq!(
        refusal_message(&error),
        "refusing to drop recommendation_contexts.candidate_factors: 0 candidate row(s) \
         missing or not represented, 1 factor row(s) missing or not represented"
    );
    assert!(
        column_exists(&client).await,
        "a refused drop keeps the column"
    );

    drop(client);
    db.drop_database().await;
}
