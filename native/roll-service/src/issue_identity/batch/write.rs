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
    user_id: i32,
    pairs: &[(i32, i32)],
) -> Result<(), CommitErr> {
    if pairs.is_empty() {
        return Ok(());
    }
    let external: Vec<i32> = pairs.iter().map(|(_, ext)| *ext).collect();
    let rows = tx
        .run_query(
            "SELECT id, external_id FROM external_identities WHERE id = ANY($1)",
            &[&external],
        )
        .await
        .map_err(failure)?;
    let ext_by_id: HashMap<i32, String> = rows
        .iter()
        .map(|row| (row.get::<_, i32>(0), row.get::<_, String>(1)))
        .collect();
    for (issue_id, ext_id) in pairs {
        let Some(external_id) = ext_by_id.get(ext_id) else {
            continue;
        };
        let Ok(comicvine_issue_id) = external_id.parse::<i32>() else {
            continue;
        };
        crate::comicvine_corrections::attach_issue_identity(
            tx,
            user_id,
            *issue_id,
            comicvine_issue_id,
            "cbl_adoption_commit",
        )
        .await
        .map_err(|e| CommitErr::Db(e))?;
    }
    Ok(())
}
