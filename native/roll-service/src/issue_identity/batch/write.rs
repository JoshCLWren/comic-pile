use super::CommitErr;
use crate::issue_identity::DbExec;
use crate::thread_issues::insert_number_in_natural_order;
use std::collections::HashMap;

pub(super) fn failure(error: tokio_postgres::Error) -> CommitErr {
    CommitErr::Db(super::super::tx_db_error(error, "batch adoption"))
}

#[derive(Default)]
pub(super) struct Series {
    pub numbers: Vec<String>,
    pub issues: HashMap<String, Comic>,
}

#[derive(Default)]
pub(super) struct Comic {
    pub id: Option<i32>,
    pub position: i32,
    pub confirmed: Vec<String>,
}

impl Series {
    // Use the same insertion rule for each occurrence. Specials and saved
    // non-monotonic orders can affect where the next numeric issue belongs.
    pub fn add(&mut self, number: String) {
        // Incremental seating (#7109): equivalent to recomputing
        // `natural_issue_order` for this one number, but O(n) instead of
        // cloning and re-sorting the whole saved order per inserted issue.
        insert_number_in_natural_order(&mut self.numbers, number.clone());
        self.issues.insert(number, Comic::default());
    }
}

pub(super) async fn persist(
    tx: &impl DbExec,
    series: &mut HashMap<i32, Series>,
    affected: &[i32],
) -> Result<Vec<i32>, CommitErr> {
    if affected.is_empty() {
        return Ok(Vec::new());
    }
    let (mut ids, mut positions) = (Vec::new(), Vec::new());
    let (mut threads, mut numbers, mut ranks) = (Vec::new(), Vec::new(), Vec::new());
    for &tid in affected {
        let group = &series[&tid];
        for (index, number) in group.numbers.iter().enumerate() {
            let issue = &group.issues[number];
            let rank = i32::try_from(index + 1)
                .map_err(|_| CommitErr::Unexpected("issue rank overflow".into()))?;
            if let Some(id) = issue.id {
                if issue.position != rank {
                    ids.push(id);
                    positions.push(rank);
                }
            } else {
                threads.push(tid);
                numbers.push(number.as_str());
                ranks.push(rank);
            }
        }
    }
    if !ids.is_empty() {
        tx.run_execute("SET CONSTRAINTS uq_issue_thread_position DEFERRED", &[])
            .await
            .map_err(failure)?;
        tx.run_execute(
            "UPDATE issues SET position=u.rank FROM unnest($1::int[], $2::int[]) u(id,rank)
                    WHERE issues.id=u.id",
            &[&ids, &positions],
        )
        .await
        .map_err(failure)?;
    }
    let rows = tx.run_query("INSERT INTO issues(thread_id,issue_number,position,status,created_at)
        SELECT tid,number,rank,'unread',NOW() FROM unnest($1::int[], $2::text[], $3::int[]) u(tid,number,rank)
        RETURNING id,thread_id,issue_number", &[&threads,&numbers,&ranks]).await.map_err(failure)?;
    let mut created_issue_ids = Vec::with_capacity(rows.len());
    for row in rows {
        let id: i32 = row.get(0);
        let tid: i32 = row.get(1);
        let number: String = row.get(2);
        let issue = series
            .get_mut(&tid)
            .and_then(|s| s.issues.get_mut(&number))
            .ok_or_else(|| CommitErr::Unexpected("inserted issue outside adoption".into()))?;
        issue.id = Some(id);
        created_issue_ids.push(id);
    }
    tx.run_execute("WITH counts AS (
        SELECT thread_id, count(*)::int total,
          (count(*) FILTER (WHERE status IS DISTINCT FROM 'read'))::int unread,
          (array_agg(id ORDER BY position,id) FILTER (WHERE status IS DISTINCT FROM 'read'))[1] next_id
        FROM issues WHERE thread_id=ANY($1) AND merged_into_issue_id IS NULL GROUP BY thread_id
    ) UPDATE threads t SET total_issues=c.total, issues_remaining=c.unread,
      next_unread_issue_id=c.next_id,
      reading_progress=CASE WHEN unread=0 THEN 'completed' WHEN unread=total THEN 'not_started' ELSE 'in_progress' END,
      status=CASE WHEN t.status='excluded' THEN t.status WHEN unread=0 THEN 'completed' ELSE 'active' END
      FROM counts c WHERE t.id=c.thread_id", &[&affected]).await.map_err(failure)?;
    Ok(created_issue_ids)
}

pub(super) async fn load(
    tx: &impl DbExec,
    tids: &[i32],
) -> Result<HashMap<i32, Series>, CommitErr> {
    let mut result = HashMap::<i32, Series>::new();
    for row in tx.run_query("SELECT i.thread_id,i.id,i.issue_number,i.position,
        ARRAY(SELECT ei.external_id::text FROM issue_external_identity_mappings m
        JOIN external_identities ei ON ei.id=m.external_identity_id
        WHERE m.issue_id=i.id AND m.status='confirmed' AND ei.provider='comicvine' AND ei.entity_type='issue')
        FROM issues i WHERE i.thread_id=ANY($1) ORDER BY thread_id,position,id FOR UPDATE OF i", &[&tids]).await.map_err(failure)?{
        let group=result.entry(row.get(0)).or_default();
        let number:String=row.get(2);
        group.numbers.push(number.clone());
        group.issues.insert(number,Comic{id:Some(row.get(1)),position:row.get(3),confirmed:row.get(4)});
    }
    Ok(result)
}

pub(super) async fn confirm(
    tx: &impl DbExec,
    _user_id: i32,
    pairs: &[(i32, i32)],
) -> Result<(), CommitErr> {
    if pairs.is_empty() {
        return Ok(());
    }
    let (ids, external): (Vec<_>, Vec<_>) = pairs.iter().copied().unzip();
    // Attach the reader's personal copy to each shared ComicVine identity.
    // Reuses existing confirmed links without altering authority (ON CONFLICT
    // DO NOTHING); a reader may attach a personal copy without edit permission
    // (#6518 A7). The same canonical row the editor created is reused.
    tx.run_execute(
        "INSERT INTO issue_external_identity_mappings
        (issue_id,external_identity_id,status,evidence_source,evidence_json,created_at,updated_at)
        SELECT DISTINCT issue,ext,'confirmed','cbl_adoption_commit','{}'::jsonb,NOW(),NOW()
        FROM unnest($1::int[],$2::int[]) u(issue,ext) ON CONFLICT DO NOTHING",
        &[&ids, &external],
    )
    .await
    .map_err(failure)?;
    // Atomically persist the global link alongside the reader association:
    // point each adopted issue at the confirmed global mapping for its
    // shared ComicVine identity, reusing the editor's canonical decision
    // without altering authority.
    tx.run_execute(
        "UPDATE issues i SET global_issue_mapping_id = g.id
         FROM issue_external_identity_mappings m
         JOIN global_comicvine_issue_mappings g
           ON g.external_identity_id = m.external_identity_id
          AND g.status = 'confirmed'
         WHERE i.id = m.issue_id AND i.id = ANY($1::int[])
           AND m.external_identity_id = ANY($2::int[])
           AND m.status = 'confirmed'
           AND i.global_issue_mapping_id IS NULL
           AND i.merged_into_issue_id IS NULL",
        &[&ids, &external],
    )
    .await
    .map_err(failure)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::test_support;

    async fn seed_bulk_confirm_fixture(connection: &mut tokio_postgres::Client) {
        connection
            .batch_execute(
                r#"INSERT INTO users (id, username, created_at, is_admin, can_edit_comicvine) VALUES
                     (1, 'editor-1', now(), true, true),
                     (2, 'reader-2', now(), false, false),
                     (3, 'disabled-admin-3', now(), true, false);
                   INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, created_at, is_blocked, is_test, manual_creator_credits, queue_position_is_manual)
                   VALUES (10, 2, 'Reader Thread', 1, 1, 'active', 1, now(), false, false, '[]', false),
                          (11, 3, 'Disabled Admin Thread', 1, 1, 'active', 1, now(), false, false, '[]', false);
                   INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
                   VALUES (100, 10, '1', 'unread', now(), 1),
                          (101, 11, '1', 'unread', now(), 1);
                   INSERT INTO external_identities (id, provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at)
                   VALUES (100, 'comicvine', 'issue', '100', 'https://comicvine.example/issue/100', '{}'::json, now(), now());
                   INSERT INTO global_comicvine_issue_mappings
                   (identity_key, external_identity_id, edition_key, publisher_key, volume_key, status, provenance_source, confidence, evidence_json, decided_by_user_id, decided_at, created_at, updated_at)
                   VALUES ('identity:comicvine:issue:100', 100, 'issue-edition:comicvine:100', '', '100', 'confirmed', 'manual_backfill', 1.0, '{}'::jsonb, 1, now(), now(), now());"#,
            )
            .await
            .expect("seed bulk confirm fixture");
    }

    /// #6518 A7/A10: a reader can attach a personal copy to an existing shared
    /// identity without edit permission; the global link and reader association
    /// are persisted atomically in one transaction.
    #[tokio::test]
    async fn batch_confirm_attaches_personal_link_and_global_pointer() {
        let state = test_support::test_state(1)
            .await
            .expect("disposable PostgreSQL required");
        let _db = test_support::reset_for_test(&state).await;
        let mut connection = db::checkout(&state).await.expect("database connection");
        seed_bulk_confirm_fixture(&mut connection).await;

        let tx = connection.transaction().await.expect("transaction");
        super::confirm(&tx, 2, &[(100, 100)])
            .await
            .unwrap_or_else(|e| panic!("reader confirm: {e}"));
        tx.commit().await.expect("commit");

        let count: i64 = connection
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings \
                 WHERE issue_id = 100 AND external_identity_id = 100 AND status = 'confirmed'",
                &[],
            )
            .await
            .expect("query personal link")
            .get(0);
        assert_eq!(count, 1, "reader personal link");

        let pointer: Option<i32> = connection
            .query_one("SELECT global_issue_mapping_id FROM issues WHERE id = 100", &[])
            .await
            .expect("query pointer")
            .get(0);
        assert!(pointer.is_some(), "global link pointer set");
    }

    /// #6518 A8/A10: two readers attach to the same shared identity without
    /// interfering with each other or altering the editor's authority.
    #[tokio::test]
    async fn batch_confirm_two_readers_share_global_without_interference() {
        let state = test_support::test_state(1)
            .await
            .expect("disposable PostgreSQL required");
        let _db = test_support::reset_for_test(&state).await;
        let mut connection = db::checkout(&state).await.expect("database connection");
        seed_bulk_confirm_fixture(&mut connection).await;

        // Reader attaches to the shared identity.
        {
            let tx = connection.transaction().await.expect("tx reader");
            super::confirm(&tx, 2, &[(100, 100)])
                .await
                .unwrap_or_else(|e| panic!("reader confirm: {e}"));
            tx.commit().await.expect("commit reader");
        }
        // A disabled admin (is_admin without can_edit_comicvine) can still
        // attach a personal copy: personal links need no edit authority.
        {
            let tx = connection.transaction().await.expect("tx disabled admin");
            super::confirm(&tx, 3, &[(101, 100)])
                .await
                .unwrap_or_else(|e| panic!("disabled admin confirm: {e}"));
            tx.commit().await.expect("commit disabled admin");
        }

        let count: i64 = connection
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings \
                 WHERE external_identity_id = 100 AND status = 'confirmed'",
                &[],
            )
            .await
            .expect("query")
            .get(0);
        assert_eq!(count, 2, "two readers share one shared identity");

        // The editor's global decision is untouched.
        let decider: Option<i32> = connection
            .query_one(
                "SELECT decided_by_user_id FROM global_comicvine_issue_mappings WHERE external_identity_id = 100",
                &[],
            )
            .await
            .expect("query")
            .get(0);
        assert_eq!(decider, Some(1), "editor's authority preserved");
    }

    /// #6518 A11: a rolled-back confirmation leaves neither a partial link nor
    /// a divergent global pointer.
    #[tokio::test]
    async fn batch_confirm_rollback_leaves_no_partial_link() {
        let state = test_support::test_state(1)
            .await
            .expect("disposable PostgreSQL required");
        let _db = test_support::reset_for_test(&state).await;
        let mut connection = db::checkout(&state).await.expect("database connection");
        seed_bulk_confirm_fixture(&mut connection).await;

        let tx = connection.transaction().await.expect("tx");
        let result = super::confirm(&tx, 2, &[(100, 100)]).await;
        assert!(
            result.is_ok(),
            "confirm succeeds before rollback: {}",
            result.err().map(|e| e.to_string()).unwrap_or_default()
        );
        let _ = tx.rollback().await.expect("rollback");

        let count: i64 = connection
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings WHERE issue_id = 100 AND external_identity_id = 100",
                &[],
            )
            .await
            .expect("query")
            .get(0);
        assert_eq!(count, 0, "no partial personal link after rollback");

        let pointer: Option<i32> = connection
            .query_one("SELECT global_issue_mapping_id FROM issues WHERE id = 100", &[])
            .await
            .expect("query")
            .get(0);
        assert_eq!(pointer, None, "no partial global pointer after rollback");
    }
}
