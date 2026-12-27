use super::{migrate_to, Scratch, NORMALIZE};
use tokio::time::{timeout, Duration};

#[tokio::test]
async fn int4_bounds_do_not_abort_backfill_or_archive_writes() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_to(&mut client, Some(NORMALIZE)).await;
    client
        .batch_execute(
            r#"
        INSERT INTO public.external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (970001, 'comicvine', 'series', '4050-970001',
                '{"start_year":"2147483647","count_of_issues":2147483648}', now(), now())
    "#,
        )
        .await
        .unwrap();
    migrate_to(&mut client, None).await;
    let projection = "SELECT start_year, issue_count FROM public.comicvine_volumes
                      WHERE external_identity_id = 970001";
    let before = client.query_one(projection, &[]).await.unwrap();
    assert_eq!(before.get::<_, Option<i32>>(0), Some(i32::MAX));
    assert_eq!(before.get::<_, Option<i32>>(1), None);
    client
        .batch_execute(
            r#"
        UPDATE public.external_identities SET metadata_json =
          '{"start_year":2147483648,"count_of_issues":"2147483647.0"}' WHERE id = 970001
    "#,
        )
        .await
        .unwrap();
    let after = client.query_one(projection, &[]).await.unwrap();
    assert_eq!(after.get::<_, Option<i32>>(0), None);
    assert_eq!(after.get::<_, Option<i32>>(1), Some(i32::MAX));
    db.drop_database().await;
}

const INSERT: &str = "INSERT INTO public.external_identities
    (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
    VALUES ($1, 'comicvine', $2, $3,
    '{\"person_credits\":[{\"id\":19,\"name\":\"Person\"}]}', now(), now())";

async fn overlapping_aliases(db: &Scratch, kind: &'static str, prefix: &'static str) {
    let mut first = db.client().await;
    let second = db.client().await;
    let observer = db.client().await;
    let pid: i32 = second
        .query_one("SELECT pg_backend_pid()", &[])
        .await
        .unwrap()
        .get(0);
    let tx = first.transaction().await.unwrap();
    let winner: i32 = if kind == "issue" { 970011 } else { 970021 };
    let loser = winner + 1;
    tx.execute(INSERT, &[&winner, &kind, &"42"]).await.unwrap();
    let second_write = tokio::spawn(async move {
        second
            .execute(INSERT, &[&loser, &kind, &format!("{prefix}-42")])
            .await
    });
    // Release the winner only when PostgreSQL itself says the other session
    // has reached its conflicting insert. No race-prone sleep or timing guess.
    let first_pid: i32 = tx
        .query_one("SELECT pg_backend_pid()", &[])
        .await
        .unwrap()
        .get(0);
    timeout(Duration::from_secs(30), async {
        loop {
            let blocked: bool = observer
                .query_one(
                    "SELECT $1::integer = ANY(pg_blocking_pids($2))",
                    &[&first_pid, &pid],
                )
                .await
                .unwrap()
                .get(0);
            if blocked {
                break;
            }
            assert!(
                !second_write.is_finished(),
                "second writer ended without contending"
            );
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the alias writer must wait for the original transaction");
    tx.commit().await.unwrap();
    assert_eq!(
        second_write.await.unwrap().unwrap(),
        1,
        "losing archive write still commits"
    );
    let count: i64 = observer
        .query_one(
            "SELECT count(*) FROM public.external_identities WHERE id IN ($1, $2)",
            &[&winner, &loser],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 2);
    let owners = if kind == "issue" {
        "SELECT external_identity_id FROM public.comicvine_issues WHERE comicvine_id = 42"
    } else {
        "SELECT external_identity_id FROM public.comicvine_volumes WHERE comicvine_id = 42"
    };
    assert_eq!(
        observer
            .query_one(owners, &[])
            .await
            .unwrap()
            .get::<_, i32>(0),
        winner
    );
    let skipped: bool = observer
        .query_one(
            "SELECT NOT public.comicvine_normalize($1::integer)",
            &[&loser],
        )
        .await
        .unwrap()
        .get(0);
    assert!(skipped, "duplicate raw identity is reported as skipped");
    if kind == "issue" {
        let edges: Vec<i32> = observer
            .query(
                "SELECT issue_external_identity_id FROM public.comicvine_issue_entities
             WHERE issue_external_identity_id IN ($1, $2)",
                &[&winner, &loser],
            )
            .await
            .unwrap()
            .iter()
            .map(|r| r.get(0))
            .collect();
        assert_eq!(
            edges,
            vec![winner],
            "only the winning issue projects credits"
        );
    }
}

#[tokio::test]
async fn competing_issue_aliases_preserve_both_archives_and_only_winner_links() {
    let db = Scratch::create_migrated().await;
    overlapping_aliases(&db, "issue", "4000").await;
    db.drop_database().await;
}

#[tokio::test]
async fn competing_volume_aliases_preserve_both_archives_and_one_typed_volume() {
    let db = Scratch::create_migrated().await;
    overlapping_aliases(&db, "series", "4050").await;
    db.drop_database().await;
}
