#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7902: the additive Roll snooze table has typed, indexed cascading ownership.

#[allow(dead_code)]
#[path = "support/comicvine.rs"]
mod comicvine;

use tokio_postgres::error::SqlState;

#[tokio::test]
async fn thread_snoozes_shape_and_parent_cascades() {
    let db = comicvine::Scratch::create_migrated().await;
    let client = db.client().await;
    let shape = client
        .query(
            "SELECT column_name, data_type, is_nullable FROM information_schema.columns
             WHERE table_schema='public' AND table_name='thread_snoozes'
             ORDER BY ordinal_position",
            &[],
        )
        .await
        .unwrap();
    let column_types: Vec<(String, String, String)> = shape
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    assert_eq!(
        column_types,
        [
            ("user_id", "integer", "NO"),
            ("thread_id", "integer", "NO"),
            ("snoozed_at", "timestamp with time zone", "NO"),
            ("snoozed_until", "timestamp with time zone", "NO"),
        ]
        .map(|(name, ty, nullable)| (name.to_owned(), ty.to_owned(), nullable.to_owned()))
    );
    let indexed_columns: Vec<Vec<String>> = client
        .query(
            "SELECT ARRAY(SELECT a.attname::text
                            FROM unnest(i.indkey) WITH ORDINALITY AS k(attnum, ord)
                            JOIN pg_attribute a ON a.attrelid=i.indrelid AND a.attnum=k.attnum
                           WHERE k.ord<=i.indnkeyatts ORDER BY k.ord)
             FROM pg_index i WHERE i.indrelid='public.thread_snoozes'::regclass
                              AND i.indisvalid AND i.indpred IS NULL",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert!(indexed_columns
        .iter()
        .any(|cols| cols == &["user_id", "snoozed_until"]));
    assert!(indexed_columns
        .iter()
        .any(|cols| cols.first().is_some_and(|c| c == "thread_id")));
    let primary: String = client
        .query_one(
            "SELECT pg_get_constraintdef(oid) FROM pg_constraint
             WHERE conrelid='public.thread_snoozes'::regclass AND contype='p'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(primary, "PRIMARY KEY (user_id, thread_id)");

    client
        .batch_execute(
            "INSERT INTO public.users(id, username) VALUES (79020, 'snooze-owner'),
              (79021, 'snooze-other');
             INSERT INTO public.threads(id, user_id, title, format, issues_remaining,
                 queue_position, status)
             VALUES (79022, 79021, 'Snoozed', 'Comic', 1, 1, 'active'),
                    (79023, 79021, 'Snoozed other', 'Comic', 1, 2, 'active');
             INSERT INTO public.thread_snoozes(user_id, thread_id, snoozed_until)
             VALUES (79020,79022,NOW()+INTERVAL '1 hour'),
                    (79020,79023,NOW()+INTERVAL '1 hour');",
        )
        .await
        .unwrap();
    let duplicate = client
        .execute(
            "INSERT INTO public.thread_snoozes(user_id,thread_id,snoozed_until)
         VALUES(79020,79022,NOW())",
            &[],
        )
        .await
        .unwrap_err();
    assert_eq!(
        duplicate.as_db_error().unwrap().code(),
        &SqlState::UNIQUE_VIOLATION
    );
    let missing_user = client
        .execute(
            "INSERT INTO public.thread_snoozes(user_id,thread_id,snoozed_until)
         VALUES(79029,79022,NOW())",
            &[],
        )
        .await
        .unwrap_err();
    assert_eq!(
        missing_user.as_db_error().unwrap().code(),
        &SqlState::FOREIGN_KEY_VIOLATION
    );
    let missing_thread = client
        .execute(
            "INSERT INTO public.thread_snoozes(user_id,thread_id,snoozed_until)
         VALUES(79020,79029,NOW())",
            &[],
        )
        .await
        .unwrap_err();
    assert_eq!(
        missing_thread.as_db_error().unwrap().code(),
        &SqlState::FOREIGN_KEY_VIOLATION
    );

    client
        .execute("DELETE FROM public.threads WHERE id=79022", &[])
        .await
        .unwrap();
    let remaining: Vec<i32> = client
        .query(
            "SELECT thread_id FROM public.thread_snoozes WHERE user_id=79020",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(remaining, vec![79023]);

    client
        .execute("DELETE FROM public.users WHERE id=79020", &[])
        .await
        .unwrap();
    let remaining = client
        .query("SELECT * FROM public.thread_snoozes", &[])
        .await
        .unwrap();
    assert!(remaining.is_empty());
    // The second parent thread survives, so the user FK was actually exercised.
    assert_eq!(
        client
            .query("SELECT id FROM public.threads WHERE id=79023", &[])
            .await
            .unwrap()
            .len(),
        1
    );
    drop(client);
    db.drop_database().await;
}
