use super::{
    guard_check, guard_fact_for_thread, j_i32, j_opt_i32, j_opt_str, j_str,
    load_collection_guard_state, AdoptionMaterializeCtx, CommitErr, JsonValue,
    MaterializedAdoption,
};
use crate::issue_identity::DbExec;
use std::collections::{HashMap, HashSet};
mod targets;
mod write;

#[derive(Clone)]
enum Target {
    Existing(i32),
    Number(i32, String),
}

pub(super) async fn materialize_adoption_entries_tx(
    tx: &impl DbExec,
    ctx: &AdoptionMaterializeCtx<'_>,
) -> Result<MaterializedAdoption, CommitErr> {
    let mut result = MaterializedAdoption::default();
    let mut missing = Vec::new();
    let mut selected = Vec::new();
    for entry in ctx.planned {
        let pos = j_i32(entry, "cbl_position");
        let decision = j_str(entry, "adoption_decision");
        let choice = ctx.series_overrides.get(&pos.to_string());
        if choice == Some(&false)
            || (choice.is_none() && matches!(decision.as_str(), "excluded" | "awaiting_opt_in"))
        {
            result.excluded_positions.push(pos);
        } else if (choice.is_none() && decision == "unresolved")
            || super::j_bool(entry, "collection_excluded")
        {
            if decision == "excluded" {
                result.excluded_positions.push(pos);
            } else {
                result.unresolved_positions.push(pos);
            }
        } else {
            if j_opt_i32(entry, "resolved_issue_id").is_none() {
                missing.push(entry);
            }
            selected.push(entry);
        }
    }
    let (tids, pending) =
        targets::resolve(tx, ctx.user_id, &missing, ctx.previous_source_issue_ids).await?;
    let facts: Vec<_> = missing
        .iter()
        .zip(&tids)
        .map(|(entry, &tid)| guard_fact_for_thread(entry, tid))
        .collect();
    let mut guard = load_collection_guard_state(tx, ctx.user_id, &facts)
        .await
        .map_err(CommitErr::Db)?;
    targets::add_guard_volumes(&mut guard, &pending);
    let mut series = write::load(tx, &tids).await?;
    let mut affected = HashSet::new();
    let mut admitted_threads = Vec::new();
    let mut targets = Vec::new();
    let mut by_identity = HashMap::<i32, Target>::new();
    let mut missing_iter = facts.iter().zip(tids);
    for entry in selected {
        let pos = j_i32(entry, "cbl_position");
        let external = j_opt_i32(entry, "external_issue_identity_id");
        let mut confirm = None;
        let mut created = false;
        let target = if let Some(id) = j_opt_i32(entry, "resolved_issue_id") {
            if j_str(entry, "resolution_status") == "resolved_via_confirmed_series_fallback" {
                confirm = external;
            }
            Target::Existing(id)
        } else {
            let (fact, tid) = missing_iter
                .next()
                .ok_or_else(|| CommitErr::Unexpected("missing adoption target".into()))?;
            if let Some((reason, _)) = guard_check(&guard, fact) {
                if reason == "collection_identity_requires_review" {
                    result.unresolved_positions.push(pos);
                } else {
                    result.excluded_positions.push(pos);
                }
                continue;
            }
            if let Some(previous) = external.and_then(|id| by_identity.get(&id)) {
                previous.clone()
            } else {
                let number = j_str(entry, "issue_number");
                let group = series.entry(tid).or_default();
                if !group.issues.contains_key(&number) {
                    group.add(number.clone());
                    affected.insert(tid);
                    created = true;
                }
                let comic = group
                    .issues
                    .get_mut(&number)
                    .ok_or_else(|| CommitErr::Unexpected("missing adoption issue".into()))?;
                let identity = j_opt_str(entry, "comicvine_issue_id");
                if !comic.confirmed.is_empty()
                    && !identity
                        .as_ref()
                        .is_some_and(|id| comic.confirmed.contains(id))
                {
                    result.unresolved_positions.push(pos);
                    continue;
                }
                if let Some(id) = identity {
                    if comic.confirmed.is_empty() {
                        comic.confirmed.push(id);
                        confirm = external;
                    }
                }
                admitted_threads.push(tid);
                Target::Number(tid, number)
            }
        };
        if let Some(ext) = external {
            by_identity.insert(ext, target.clone());
        }
        if created {
            result.created_positions.push(pos);
        } else {
            result.reused_positions.push(pos);
        }
        targets.push((target, confirm));
    }
    result.created_artifacts.thread_ids =
        targets::insert_admitted(tx, ctx.user_id, pending, &admitted_threads).await?;
    let changed: Vec<_> = affected.into_iter().collect();
    if !admitted_threads.is_empty() {
        tx.run_execute("WITH missing AS (
            SELECT id, row_number() OVER (ORDER BY array_position($2::int[],id)) AS offset_rank
            FROM threads WHERE user_id=$1 AND id=ANY($2) AND queue_position < 1 AND status <> 'excluded'
        ) UPDATE threads t SET queue_position=
            (SELECT COALESCE(MAX(queue_position),0) FROM threads WHERE user_id=$1) + missing.offset_rank
            FROM missing WHERE missing.id=t.id", &[&ctx.user_id,&admitted_threads])
            .await.map_err(write::failure)?;
    }
    result.created_artifacts.issue_ids = write::persist(tx, &mut series, &changed).await?;
    let mut pairs = Vec::new();
    for (target, confirm) in targets {
        let id = match target {
            Target::Existing(id) => id,
            Target::Number(tid, number) => series[&tid].issues[&number]
                .id
                .ok_or_else(|| CommitErr::Unexpected("missing saved issue".into()))?,
        };
        if let Some(ext) = confirm {
            pairs.push((id, ext));
        }
        result.adopted_issue_ids.push(id);
    }
    crate::comicvine_corrections::attach_batch(tx, ctx.user_id, &pairs, "cbl_adoption_commit")
        .await.map_err(|err| match err {
            crate::ApiError::Conflict(detail) => CommitErr::Stale(detail),
            other => CommitErr::Db(other),
        })?;
    Ok(result)
}
