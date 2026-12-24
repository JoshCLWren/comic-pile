//! #7883: v1 creator inputs read the typed ComicVine credit rows. One issue
//! for each credit key that the import reads, with comma-joined roles,
//! repeated entries, string ids and entries that the import must skip.

use super::*;

async fn seed_issue(
    conn: &deadpool_postgres::Object,
    thread_id: i32,
    user_id: i32,
    number: i32,
    metadata: serde_json::Value,
) -> i32 {
    let issue_id: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, position, created_at)
             VALUES ($1, $2::int::text, 'read', $2, now()) RETURNING id",
            &[&thread_id, &number],
        )
        .await
        .expect("insert issue")
        .get(0);
    let external_id = (78_830_000 + number).to_string();
    let identity_id: i32 = conn
        .query_one(
            "INSERT INTO external_identities
             (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', 'issue', $1, ($2::text)::json, now(), now()) RETURNING id",
            &[&external_id, &metadata.to_string()],
        )
        .await
        .expect("insert identity")
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings
         (issue_id, external_identity_id, status, created_at, updated_at, evidence_json)
         VALUES ($1, $2, 'confirmed', now(), now(), '{}'::json)",
        &[&issue_id, &identity_id],
    )
    .await
    .expect("confirm mapping");
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, rating)
         VALUES ('rate', now(), $1, $2, $3, 4.0)",
        &[&user_id, &thread_id, &issue_id],
    )
    .await
    .expect("rate issue");
    issue_id
}

fn roles_of(inputs: &SummaryInputs, issue_id: i32) -> Vec<(i64, String, Vec<String>)> {
    let mut found: Vec<(i64, String, Vec<String>)> = inputs
        .issue_creator_credits
        .get(&issue_id)
        .map(|credits| {
            credits
                .iter()
                .map(|c| (c.external_id, c.display_name.clone(), c.roles.clone()))
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

#[tokio::test]
async fn typed_credits_cover_every_credit_key_and_role_shape() {
    let state = crate::test_support::test_state(4)
        .await
        .expect("disposable creator test database");
    let _guard = crate::test_support::reset_for_test(&state).await;
    let conn = crate::db::checkout(&state).await.expect("seed database");
    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, created_at) VALUES ('typed-7883', now()) RETURNING id",
            &[],
        )
        .await
        .expect("insert user")
        .get(0);
    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (user_id, title, status, issues_remaining, queue_position, created_at)
             VALUES ($1, 'Typed credits', 'active', 0, 1, now()) RETURNING id",
            &[&user_id],
        )
        .await
        .expect("insert thread")
        .get(0);
    let joined = seed_issue(&conn, thread_id, user_id, 1, serde_json::json!({
        "creator_credits": [{"id": 501, "name": " Ann Writer ", "role": "writer, penciler, "}]
    }))
    .await;
    let person = seed_issue(&conn, thread_id, user_id, 2, serde_json::json!({
        "person_credits": [{"id": 502, "name": "Bo Cover", "role": "cover"}]
    }))
    .await;
    let raw = seed_issue(&conn, thread_id, user_id, 3, serde_json::json!({
        "raw_provider_payload": {"person_credits": [{"id": 503, "name": "Cy Ink", "role": "inker"}]}
    }))
    .await;
    let repeated = seed_issue(&conn, thread_id, user_id, 4, serde_json::json!({
        "creator_credits": [
            {"id": 501, "name": "Ann Writer", "role": "writer"},
            {"id": 501, "name": "Ann Writer", "role": "colorist"},
            {"id": "504", "name": "Di Nobody", "role": null}
        ]
    }))
    .await;
    let skipped = seed_issue(&conn, thread_id, user_id, 5, serde_json::json!({
        "creator_credits": [
            {"id": "x-505", "name": "Bad Id", "role": "writer"},
            {"id": 506, "name": "  ", "role": "writer"}
        ]
    }))
    .await;
    drop(conn);

    let inputs = load_full_inputs(&state, user_id).await.expect("read typed credits");
    let writer = |roles: &[&str]| roles.iter().map(|r| r.to_string()).collect::<Vec<_>>();
    assert_eq!(
        roles_of(&inputs, joined),
        vec![(501, "Ann Writer".into(), writer(&["penciler", "writer"]))]
    );
    assert_eq!(roles_of(&inputs, person), vec![(502, "Bo Cover".into(), writer(&["cover"]))]);
    assert_eq!(roles_of(&inputs, raw), vec![(503, "Cy Ink".into(), writer(&["inker"]))]);
    assert_eq!(
        roles_of(&inputs, repeated),
        vec![
            (501, "Ann Writer".into(), writer(&["colorist", "writer"])),
            (504, "Di Nobody".into(), vec![]),
        ]
    );
    assert!(roles_of(&inputs, skipped).is_empty());
    assert_eq!(
        inputs.issues_with_creator_metadata,
        HashSet::from([joined, person, raw, repeated])
    );

    let coverage = build_coverage(&inputs);
    assert_eq!(coverage.rated_issues_total, 5);
    assert_eq!(coverage.rated_issues_with_creator_metadata, 4);

    // Headline roles only: Ann on two issues, Cy on one. Cover, colorist-free
    // credits and a credit with no role give no headline rating.
    let list = creator_list_from_inputs(&inputs, None, "name", 20, 0, 0);
    let rated: Vec<(String, i64)> = list
        .items
        .iter()
        .map(|i| (i.canonical_creator_key.clone(), i.ratings_count))
        .collect();
    assert_eq!(
        rated,
        vec![("creator:501".to_string(), 2), ("creator:503".to_string(), 1)]
    );
    assert_eq!(
        list.items[0].normalized_roles,
        writer(&["colorist", "penciler", "writer"])
    );
}
