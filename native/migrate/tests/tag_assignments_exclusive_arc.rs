#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7893: run the additive migration against pre-cutover data, never production.
#[path = "support/comicvine.rs"]
mod comicvine;

const MIGRATION: &str =
    include_str!("../migrations/U1798040113__tag_assignments_exclusive_arc.sql");

// Keep just the legacy columns and constraints the migration operates on.
const BEFORE: &str = r#"
CREATE TABLE public.tags (id integer PRIMARY KEY);
CREATE TABLE public.issues (id integer PRIMARY KEY);
CREATE TABLE public.threads (id integer PRIMARY KEY);
CREATE TABLE public.custom_cbl_lists (id integer PRIMARY KEY);
CREATE TABLE public.tag_assignments (
    id integer PRIMARY KEY, tag_id integer NOT NULL REFERENCES public.tags ON DELETE CASCADE,
    target_type varchar(50) NOT NULL, target_id integer NOT NULL, created_at timestamptz NOT NULL,
    UNIQUE (tag_id,target_type,target_id)
);
INSERT INTO public.tags VALUES (1), (2);
INSERT INTO public.issues VALUES (10), (11);
INSERT INTO public.threads VALUES (10);
INSERT INTO public.custom_cbl_lists VALUES (10);
INSERT INTO public.tag_assignments VALUES
    (101,1,'Issue',10,'2020-01-01Z'), (102,1,'Thread',10,'2020-02-01Z'),
    (103,1,'ReadingList',10,'2020-03-01Z');
"#;

const AFTER: &str = r#"
DO $$
BEGIN
    IF (SELECT count(*) FROM public.tag_assignments_arc) <> 3 OR EXISTS (
        SELECT 1 FROM public.tag_assignments a
        LEFT JOIN public.tag_assignments_arc b ON
            (a.id,a.tag_id,a.created_at) = (b.id,b.tag_id,b.created_at) AND
            (CASE a.target_type WHEN 'Issue' THEN b.issue_id WHEN 'Thread' THEN b.thread_id
                WHEN 'ReadingList' THEN b.custom_cbl_list_id END) = a.target_id
        WHERE b.id IS NULL
    ) THEN RAISE EXCEPTION 'backfill lost an assignment, its timestamp, or its target kind'; END IF;

    -- All four cascading FKs have a non-partial, valid leading index.
    IF 4 <> (SELECT count(*) FROM pg_constraint c WHERE c.contype='f'
              AND c.conrelid='public.tag_assignments_arc'::regclass AND c.confdeltype='c'
              AND EXISTS (SELECT 1 FROM pg_index i WHERE i.indrelid=c.conrelid
                AND i.indisvalid AND i.indpred IS NULL AND i.indkey[0]=c.conkey[1]))
    THEN RAISE EXCEPTION 'missing cascade or FK index'; END IF;

    BEGIN
        INSERT INTO public.tag_assignments_arc VALUES (400,2,now(),10,10,NULL);
        RAISE EXCEPTION 'accepted two arcs';
    EXCEPTION WHEN check_violation THEN NULL; END;
    BEGIN
        INSERT INTO public.tag_assignments_arc VALUES (400,2,now(),NULL,NULL,NULL);
        RAISE EXCEPTION 'accepted no arc';
    EXCEPTION WHEN check_violation THEN NULL; END;
    BEGIN
        INSERT INTO public.tag_assignments_arc VALUES (400,1,now(),10,NULL,NULL);
        RAISE EXCEPTION 'accepted duplicate issue membership';
    EXCEPTION WHEN unique_violation THEN NULL; END;

    INSERT INTO public.tag_assignments VALUES (104,2,'Issue',11,'2020-04-01Z');
    UPDATE public.tag_assignments SET target_type='Thread',target_id=10, id=105,
        created_at='2020-05-01Z' WHERE id=104;
    UPDATE public.tag_assignments SET target_id=10 WHERE id=105;
    IF EXISTS (SELECT 1 FROM public.tag_assignments_arc WHERE id=104) OR
        NOT EXISTS (SELECT 1 FROM public.tag_assignments_arc WHERE id=105 AND tag_id=2
          AND thread_id=10 AND issue_id IS NULL AND created_at='2020-05-01Z')
    THEN RAISE EXCEPTION 'insert/update mirroring failed'; END IF;

    -- An invalid new writer cannot leave a legacy-only row behind.
    BEGIN
        INSERT INTO public.tag_assignments VALUES (106,1,'Issue',404,now());
        RAISE EXCEPTION 'writer accepted an orphan';
    EXCEPTION WHEN foreign_key_violation THEN NULL; END;
    IF EXISTS (SELECT 1 FROM public.tag_assignments WHERE id=106)
    THEN RAISE EXCEPTION 'invalid writer was not atomic'; END IF;

    DELETE FROM public.tag_assignments WHERE id=105;
    IF EXISTS (SELECT 1 FROM public.tag_assignments_arc WHERE id=105)
    THEN RAISE EXCEPTION 'delete mirroring failed'; END IF;

    -- Historical kinds stay legacy-only: the write succeeds, no arc row
    -- appears, moving to a canonical kind mirrors, and moving back
    -- removes the arc row again.
    INSERT INTO public.tag_assignments VALUES (107,1,'ContinuityPlan',10,now());
    IF EXISTS (SELECT 1 FROM public.tag_assignments_arc WHERE id=107)
    THEN RAISE EXCEPTION 'historical kind gained an arc row'; END IF;
    UPDATE public.tag_assignments SET target_type='Issue',target_id=11 WHERE id=107;
    IF NOT EXISTS (SELECT 1 FROM public.tag_assignments_arc WHERE id=107 AND issue_id=11)
    THEN RAISE EXCEPTION 'historical row moving to Issue was not mirrored'; END IF;
    UPDATE public.tag_assignments SET target_type='ContinuityPlan',target_id=10 WHERE id=107;
    IF EXISTS (SELECT 1 FROM public.tag_assignments_arc WHERE id=107)
    THEN RAISE EXCEPTION 'row moving to a historical kind kept its arc row'; END IF;
    DELETE FROM public.tag_assignments WHERE id=107;
    DELETE FROM public.threads WHERE id=10;
    DELETE FROM public.custom_cbl_lists WHERE id=10;
    IF ARRAY(SELECT id FROM public.tag_assignments_arc ORDER BY id) <> ARRAY[101]
    THEN RAISE EXCEPTION 'target cascade missing or crossed target kinds'; END IF;
    IF (SELECT count(*) FROM public.tag_assignments) <> 3
    THEN RAISE EXCEPTION 'legacy rollback copy modified'; END IF;
END $$;
"#;

#[tokio::test]
async fn backfill_mirror_constraints_and_cascades() {
    let db = comicvine::Scratch::create().await;
    let mut client = db.client().await;
    client.batch_execute(BEFORE).await.unwrap();
    // Validate a truly absent target, a case-mismatched wire kind, and a
    // historical kind already present before the migration: the backfill
    // must raise for all of them, even though new historical-kind writes
    // after the migration stay legacy-only (covered in AFTER).
    for (kind, target) in [
        ("Issue", 404),
        ("issue", 10),
        ("ReadingList", 404),
        ("ContinuityPlan", 10),
    ] {
        let tx = client.transaction().await.unwrap();
        tx.execute(
            "INSERT INTO public.tag_assignments VALUES (404,1,$1,$2,now())",
            &[&kind, &target],
        )
        .await
        .unwrap();
        let err = tx.batch_execute(MIGRATION).await.unwrap_err();
        assert!(err
            .as_db_error()
            .unwrap()
            .message()
            .contains("cannot map tag assignment 404"));
        tx.rollback().await.unwrap();
    }
    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.batch_execute(AFTER).await.unwrap();
    tx.commit().await.unwrap();
    drop(client);
    db.drop_database().await;
}
