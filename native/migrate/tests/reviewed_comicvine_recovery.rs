#![allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "support/comicvine.rs"]
mod support;

const CANONICAL: &str =
    include_str!("../migrations/V18__exact_comicvine_provider_relationships.sql");
const REVIEWED: &str = include_str!("../migrations/V19__reviewed_comicvine_issue_identities.sql");

#[tokio::test]
async fn authority_issues_keep_their_personal_ids_and_link_to_three_runs() {
    let db = support::Scratch::create().await;
    let client = db.client().await;
    for sql in [
        include_str!("../migrations/V1__baseline.sql"),
        "RESET ALL",
        include_str!("../migrations/V2__queue_exclusion_groups.sql"),
        include_str!("../migrations/V14__global_comicvine_identity_mappings.sql"),
        include_str!("fixtures/authority_recovery.sql"),
        include_str!("../migrations/V15__global_comicvine_mapping_backfill.sql"),
        include_str!("../migrations/V16__global_comicvine_mapping_backfill_dedupe.sql"),
    ] {
        client.batch_execute(sql).await.unwrap();
    }
    // Reproduce the observed V16 links, including the wrong original-run parent.
    client.batch_execute("UPDATE issues SET global_issue_mapping_id = (SELECT id FROM global_comicvine_issue_mappings WHERE external_identity_id=201)").await.unwrap();
    let mut previous = None;
    for _ in 0..2 {
        for migration in [CANONICAL, REVIEWED] {
            client.batch_execute(migration).await.unwrap();
        }
        let rows = client
            .query(
                "SELECT i.id,i.status,g.identity_key,s.identity_key,g.updated_at::text
             FROM issues i JOIN global_comicvine_issue_mappings g ON g.id=i.global_issue_mapping_id
             JOIN global_comicvine_series_mappings s ON s.id=g.series_mapping_id ORDER BY i.id",
                &[],
            )
            .await
            .unwrap();
        let actual: Vec<(i32, String, String, String, String)> = rows
            .iter()
            .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4)))
            .collect();
        assert_eq!(actual.len(), 3);
        for (row, (id, status, issue, volume)) in actual.iter().zip([
            (1000, "read", 53619, 7499),
            (1119159, "unread", 98086, 11205),
            (1119244, "unread", 135224, 22539),
        ]) {
            assert_eq!((row.0, row.1.as_str()), (id, status));
            assert_eq!(row.2, format!("identity:comicvine:issue:{issue}"));
            assert_eq!(row.3, format!("identity:comicvine:series:{volume}"));
        }
        if let Some(before) = previous.replace(actual.clone()) {
            assert_eq!(before, actual);
        }
    }
    drop(client);
    db.drop_database().await;
}
