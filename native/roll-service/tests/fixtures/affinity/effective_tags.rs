//! #7169: effective tag inputs with real ownership and canonical membership.
//! #7170 layer: unprefixed custom tags now also become custom features.

use super::*;
use comicpile_roll_service::creators_v2::affinity_loading::load_creator_affinity_input;

async fn tag(conn: &Conn, name: &str, scope: &str, owner: Option<i32>) -> i32 {
    conn.query_one(
        "INSERT INTO tags(name,normalized_name,scope,owner_user_id,color,created_at,updated_at)
         VALUES ($1::text,lower($1::text),$2,$3,'#225588',NOW(),NOW()) RETURNING id",
        &[&name, &scope, &owner],
    )
    .await
    .unwrap()
    .get(0)
}

async fn list(conn: &Conn, owner: i32, name: &str, issue_id: i32) -> i32 {
    let id: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_lists(user_id,name,created_at,updated_at,mode)
         VALUES ($1,$2,NOW(),NOW(),'strict') RETURNING id",
            &[&owner, &name],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO custom_cbl_entries(list_id,issue_id,position,created_at)
         VALUES ($1,$2,1,NOW())",
        &[&id, &issue_id],
    )
    .await
    .unwrap();
    id
}

async fn assign(
    conn: &Conn,
    tag_id: i32,
    kind: &str,
    target: i32,
) -> chrono::DateTime<chrono::Utc> {
    conn.query_one(
        "INSERT INTO tag_assignments_arc(tag_id,created_at,issue_id,thread_id,custom_cbl_list_id)
         VALUES ($1,'2026-01-02T12:34:56Z'::timestamptz,
           CASE WHEN $2 = 'Issue' THEN $3::int4 END,
           CASE WHEN $2 = 'Thread' THEN $3::int4 END,
           CASE WHEN $2 = 'ReadingList' THEN $3::int4 END) RETURNING created_at",
        &[&tag_id, &kind, &target],
    )
    .await
    .unwrap()
    .get(0)
}

#[tokio::test]
async fn effective_tags_preserve_canonical_sources_timestamps_and_reader_visibility() {
    let (state, _, _, reader, _guard) = setup_user("affinity-tags").await;
    let (_, _, other) = register_user(&state, &format!("other-tags-{}", unique_suffix())).await;
    let c = comicpile_roll_service::db::checkout(&state).await.unwrap();
    let home = thread(&c, reader, "Reader series").await;
    let target = issue(&c, home, "1", 1, "unread").await;
    let history = issue(&c, home, "2", 2, "read").await;
    let unneeded = issue(&c, home, "3", 3, "unread").await;
    rate(&c, reader, home, history, 4.0).await;
    let duplicate_thread = thread(&c, reader, "Duplicate").await;
    let duplicate = issue(&c, duplicate_thread, "1", 1, "unread").await;
    let identity =
        metadata_identity(&c, target, &format!("tag-{}", unique_suffix()), json!({})).await;
    map_identity(&c, duplicate, identity).await;

    let global = tag(&c, "X-Men", "global", None).await;
    let own = tag(&c, "My Tags", "private", Some(reader)).await;
    let foreign = tag(&c, "Foreign Tag", "private", Some(other)).await;
    let former_plan_tag = tag(&c, "Former Plan", "global", None).await;
    let other_list_tag = tag(&c, "Other List", "global", None).await;
    let only_unread = tag(&c, "Out of Population", "global", None).await;
    let list_id = list(&c, reader, "Canonical list", target).await;
    let second_list = list(&c, reader, "Second canonical list", target).await;
    // The generic assignment table can contain migrated or stale entries.
    // Even if a foreign list references an owned issue, it cannot give tags.
    let other_list = list(&c, other, "Not this reader's list", target).await;

    let stamp = assign(&c, global, "Issue", target).await;
    assign(&c, global, "Thread", home).await;
    assign(&c, global, "ReadingList", list_id).await;
    assign(&c, global, "ReadingList", second_list).await;
    let second_stamp: chrono::DateTime<chrono::Utc> = c
        .query_one(
            "UPDATE tag_assignments SET created_at=created_at + interval '1 hour'
         WHERE tag_id=$1 AND target_type='ReadingList' AND target_id=$2 RETURNING created_at",
            &[&global, &second_list],
        )
        .await
        .unwrap()
        .get(0);
    assign(&c, own, "Issue", duplicate).await;
    assign(&c, foreign, "Issue", target).await;
    assign(&c, former_plan_tag, "ContinuityPlan", list_id).await;
    assign(&c, other_list_tag, "ReadingList", other_list).await;
    assign(&c, only_unread, "Issue", unneeded).await;
    drop(c);

    let input = load_creator_affinity_input(&state, reader, i64::from(duplicate))
        .await
        .unwrap();
    assert!(input.target_owned);
    // #7170: unprefixed custom tags participate as their own features.
    assert_eq!(
        input
            .target_features
            .iter()
            .map(|f| (f.namespace.as_str(), f.stable_id.as_str()))
            .collect::<Vec<_>>(),
        vec![("custom", "tag:my tags"), ("custom", "tag:x-men")]
    );
    assert_eq!(input.target_issue_id, target.to_string());
    assert_eq!(input.history.len(), 1);
    let tags = &input.tags_by_issue[&i64::from(target)];
    assert_eq!(
        tags.iter().map(|tag| tag.id).collect::<Vec<_>>(),
        [global, own]
    );
    assert_eq!(tags[0].normalized_name, "x-men");
    assert_eq!(tags[0].scope, "global");
    let sources: Vec<_> = tags[0]
        .sources
        .iter()
        .map(|s| {
            let expected = if s.target_type == "ReadingList" && s.target_id == second_list {
                second_stamp
            } else {
                stamp
            };
            assert_eq!(s.assigned_at, expected);
            (s.target_type.as_str(), s.target_id)
        })
        .collect();
    assert_eq!(
        sources,
        [
            ("Issue", target),
            ("ReadingList", list_id),
            ("ReadingList", second_list),
            ("Thread", home),
        ]
    );
    assert_eq!(tags[1].scope, "private");
    assert_eq!(tags[1].sources.iter().next().unwrap().target_id, duplicate);
    assert_eq!(input.tags_by_issue[&i64::from(history)][0].sources.len(), 1);
    assert!(!input.tags_by_issue.contains_key(&i64::from(unneeded)));
    assert!(!input.tags_by_issue.contains_key(&i64::from(duplicate)));

    let c = comicpile_roll_service::db::checkout(&state).await.unwrap();
    c.execute(
        "DELETE FROM custom_cbl_entries WHERE list_id=$1 AND issue_id=$2",
        &[&list_id, &target],
    )
    .await
    .unwrap();
    drop(c);
    let after = load_creator_affinity_input(&state, reader, i64::from(target))
        .await
        .unwrap();
    let tag_after = &after.tags_by_issue[&i64::from(target)][0];
    assert_eq!(tag_after.id, global);
    assert_eq!(tag_after.sources.len(), 3);
    assert_eq!(
        tag_after
            .sources
            .iter()
            .filter(|s| s.target_type == "ReadingList")
            .map(|s| (s.target_id, s.assigned_at))
            .collect::<Vec<_>>(),
        [(second_list, second_stamp)],
    );

    let denied = load_creator_affinity_input(&state, other, i64::from(target))
        .await
        .unwrap();
    assert!(!denied.target_owned);
    assert!(denied.tags_by_issue.is_empty());
}
