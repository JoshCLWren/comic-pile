use super::*;

// The list still owns all 130 entries. Only the reader's active memberships
// belong on the boundary; stored read history is independent of that view.
#[tokio::test]
async fn saved_skips_and_exclusions_do_not_advertise_authored_membership() {
    let (state, _db) = database().await.expect("disposable database");
    let (token, csrf, owner) = register(&state, "boundary-active-reader").await;
    let (other_token, other_csrf, _) = register(&state, "boundary-other-reader").await;
    let db = state.pool.get().await.unwrap();
    let mut threads = Vec::<i32>::new();
    for (queue, title, total, read) in [(1, "Black Panther", 24, 12), (2, "Other", 107, 0)] {
        let thread: i32 = db
            .query_one(
                "INSERT INTO threads (user_id,title,queue_position,status,issues_remaining,created_at)
                 VALUES ($1,$2,$3,'active',$4,NOW()) RETURNING id",
                &[&owner, &title, &queue, &(total - read)],
            )
            .await
            .unwrap()
            .get(0);
        db.execute(
            "INSERT INTO issues (thread_id,issue_number,position,status,read_at,created_at)
             SELECT $1,n::text,n,CASE WHEN n <= $3 THEN 'read' ELSE 'unread' END,
                    CASE WHEN n <= $3 THEN NOW() END,NOW() FROM generate_series(1,$2::integer) n",
            &[&thread, &total, &read],
        )
        .await
        .unwrap();
        db.execute(
            "UPDATE threads SET next_unread_issue_id=(SELECT id FROM issues WHERE
             thread_id=$1 AND status='unread' ORDER BY position LIMIT 1) WHERE id=$1",
            &[&thread],
        )
        .await
        .unwrap();
        threads.push(thread);
    }
    let list: i32 = db
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id,name,mode,created_at,updated_at)
             VALUES ($1,'Ultimate Universe','loose',NOW(),NOW()) RETURNING id",
            &[&owner],
        )
        .await
        .unwrap()
        .get(0);
    db.execute(
        "INSERT INTO custom_cbl_entries (list_id,issue_id,position,created_at,gate,skipped)
         SELECT $1,id,CASE WHEN thread_id=$2 THEN position ELSE 23+position END,NOW(),'none',
                thread_id=$2 FROM issues WHERE (thread_id=$2 AND position<=23) OR thread_id=$3",
        &[&list, &threads[0], &threads[1]],
    )
    .await
    .unwrap();
    let history: String = db
        .query_one(
            "WITH inserted AS (INSERT INTO events (user_id,type,thread_id,issue_id,rating)
             SELECT $1,'rate',$2,id,4.5 FROM issues WHERE thread_id=$2 AND position=1
             RETURNING *) SELECT to_jsonb(inserted)::text FROM inserted",
            &[&owner, &threads[0]],
        )
        .await
        .unwrap()
        .get(0);
    let get = || {
        send(
            &state,
            (&token, &csrf),
            "POST",
            "/api/v2/reading-boundaries",
            Some(json!({ "thread_ids": threads })),
        )
    };
    let issue =
        |body: &Value, thread: i32| body["threads"][thread.to_string()]["next"]["issue"].clone();
    let (status, saved) = get().await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let panther = issue(&saved, threads[0]);
    assert_eq!(panther["issue_number"], "13");
    assert_eq!(panther["reading_lists"], json!([]));
    assert_eq!(
        issue(&saved, threads[1])["reading_lists"][0]["list_id"],
        list
    );
    let issue_id = panther["issue_id"].as_i64().unwrap() as i32;
    let same_name: i32 = db
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id,name,mode,created_at,updated_at)
             VALUES ($1,'Ultimate Universe','strict',NOW(),NOW()) RETURNING id",
            &[&owner],
        )
        .await
        .unwrap()
        .get(0);
    db.execute(
        "INSERT INTO custom_cbl_entries (list_id,issue_id,position,created_at,gate,skipped)
         VALUES ($1,$2,1,NOW(),'none',false)",
        &[&same_name, &issue_id],
    )
    .await
    .unwrap();
    let (_, mixed) = get().await;
    assert_eq!(
        issue(&mixed, threads[0])["reading_lists"],
        json!([{"list_id": same_name, "name": "Ultimate Universe", "mode": "strict"}])
    );
    db.execute(
        "UPDATE custom_cbl_entries SET skipped=false WHERE list_id=$1 AND issue_id=$2",
        &[&list, &issue_id],
    )
    .await
    .unwrap();
    let (_, restored) = get().await;
    assert_eq!(
        issue(&restored, threads[0])["reading_lists"],
        json!([
            {"list_id": list, "name": "Ultimate Universe", "mode": "loose"},
            {"list_id": same_name, "name": "Ultimate Universe", "mode": "strict"}
        ])
    );
    db.execute(
        "INSERT INTO collection_exclusions (user_id,issue_id,created_at) VALUES ($1,$2,NOW())",
        &[&owner, &issue_id],
    )
    .await
    .unwrap();
    let (status, excluded) = get().await;
    assert_eq!(status, StatusCode::OK, "{excluded}");
    assert_ne!(issue(&excluded, threads[0])["issue_id"], issue_id);
    db.execute(
        "DELETE FROM collection_exclusions WHERE user_id=$1 AND issue_id=$2",
        &[&owner, &issue_id],
    )
    .await
    .unwrap();
    let (_, unexcluded) = get().await;
    assert_eq!(issue(&unexcluded, threads[0]), issue(&restored, threads[0]));
    let row = db
        .query_one(
            "SELECT count(*) AS total, count(*) FILTER (WHERE skipped) AS skipped,
                count(*) FILTER (WHERE i.read_at IS NOT NULL) AS already_read
         FROM custom_cbl_entries e JOIN issues i ON i.id=e.issue_id WHERE list_id=$1",
            &[&list],
        )
        .await
        .unwrap();
    assert_eq!(
        (
            row.get::<_, i64>(0),
            row.get::<_, i64>(1),
            row.get::<_, i64>(2)
        ),
        (130, 22, 12)
    );
    let preserved: String = db
        .query_one(
            "SELECT to_jsonb(e)::text FROM events e WHERE user_id=$1 AND type='rate' AND thread_id=$2",
            &[&owner, &threads[0]],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(preserved, history);
    let (status, _) = send(
        &state,
        (&other_token, &other_csrf),
        "POST",
        "/api/v2/reading-boundaries",
        Some(json!({ "thread_ids": threads })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
