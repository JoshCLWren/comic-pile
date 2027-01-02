//! Decoder for the compact Reading List snapshot (#7785).
//!
//! It turns the compact wire form back into the rows the full snapshot
//! returns and hands them to the same [`assemble_snapshot`], so there is one
//! copy of every reading rule. The result answers "which issue of each active
//! series is next, and is it blocked": eligible frontiers, the empty-pool
//! reason and the graph status. It has no titles, issue numbers, list names,
//! provenance or stored Queue flags, so do not build blocker text from it.
use super::{
    assemble_snapshot, EntryRow, ExclusionRow, IssueRow, IssueVolumeRow, ListRow, OptionInputs,
    OverlapRow, PrerequisiteRow, ReleaseContextRow, RollFilterIssueTagHitRow, RollTagFilterRow,
    SnapshotRows, ThreadRow, VolumeEvidenceRow,
};
use crate::{
    auth::AuthenticatedUser, db, reading_constraints::ValidatedReadingInputs, ApiError, AppState,
};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

mod sql;
pub(crate) use sql::compact_snapshot_ctes;

#[cfg(test)]
mod tests;

#[derive(Debug, Deserialize)]
pub(crate) struct CompactSnapshot {
    /// Thread status to `|`-separated `id,queue_position,issue,issue...` records.
    threads: BTreeMap<String, String>,
    /// List id, mode and its delta-encoded entries in reading order.
    lists: Vec<(i32, String, String)>,
    /// List id, issue id and gate, for each entry that has one.
    gates: Vec<(i32, i32, String)>,
    /// List id, issue id and entry id, for each entry without an owned issue.
    dangling_entries: Vec<(i32, i32, i32)>,
    /// `|`-separated `id,source,target,has_origin` records.
    prerequisites: String,
    evidence: Vec<(i32, String, String, String)>,
    overlaps: Vec<OverlapRow>,
    exclusions: Vec<ExclusionRow>,
    issue_volumes: Vec<(i32, String, String)>,
    /// Issue id, reader date and raw provider date; only dates that can gate.
    release_dates: Vec<(i32, Option<String>, Option<String>)>,
    roll_tag_filter: Option<RollTagFilterRow>,
    tag_hits: Vec<(String, i32, i32)>,
    snapshot_counts: crate::reading_snapshot_sql::SnapshotCounts,
    release_context: ReleaseContextRow,
}

/// Read the compact snapshot and validate it, containing any existing cycle to
/// its own subgraph as [`super::load_option_inputs_contained`] does.
pub(crate) async fn load_contained(
    state: &AppState,
    user: AuthenticatedUser,
) -> Result<ValidatedReadingInputs, ApiError> {
    let connection = db::checkout(state).await?;
    let row = db::query_one_optional(state, connection, snapshot_sql(), &[&user.id()])
        .await?
        .ok_or_else(invalid)?;
    decode_contained(&row)
}

/// [`load_contained`] for only the series that can bear on `issue_id`, keeping
/// that issue even once read (#8383). An issue the reader does not own is
/// simply absent from the result.
pub(crate) async fn load_contained_around_issue(
    state: &AppState,
    user: AuthenticatedUser,
    issue_id: i32,
) -> Result<ValidatedReadingInputs, ApiError> {
    static SQL: OnceLock<String> = OnceLock::new();
    // The component walk is recursive, so the whole `WITH` list is declared so.
    let sql = SQL.get_or_init(|| {
        statement("RECURSIVE ", &sql::compact_snapshot_ctes_around_issue())
    });
    let connection = db::checkout(state).await?;
    let row = db::query_one_optional(state, connection, sql, &[&user.id(), &issue_id])
        .await?
        .ok_or_else(invalid)?;
    decode_contained(&row)
}

/// [`load_contained`] on the caller's transaction, for a writer that already
/// holds the reader's lock.
pub(crate) async fn load_contained_in_transaction(
    transaction: &tokio_postgres::Transaction<'_>,
    user: AuthenticatedUser,
) -> Result<ValidatedReadingInputs, ApiError> {
    let row = transaction
        .query_opt(snapshot_sql(), &[&user.id()])
        .await
        .map_err(db::query_error)?
        .ok_or_else(invalid)?;
    decode_contained(&row)
}

fn snapshot_sql() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| statement("", &compact_snapshot_ctes()))
}

fn statement(recursive: &str, ctes: &str) -> String {
    format!(
        "WITH {recursive}me AS (SELECT $1::int AS user_id),\n{ctes}\nSELECT value::text FROM snapshot"
    )
}

fn decode_contained(row: &tokio_postgres::Row) -> Result<ValidatedReadingInputs, ApiError> {
    let encoded = db::snapshot_cost::read_projection(row)?;
    let snapshot = serde_json::from_str(&encoded).map_err(|error| {
        tracing::error!(%error, "Invalid compact reading snapshot");
        invalid()
    })?;
    super::validated_contained(assemble_compact(snapshot)?)
}

fn invalid() -> ApiError {
    ApiError::Internal("Invalid reading snapshot".to_string())
}

/// Parse `|`-separated records of `,`-separated integers.
fn records(encoded: &str) -> impl Iterator<Item = Result<Vec<i64>, ApiError>> + '_ {
    encoded
        .split('|')
        .filter(|record| !record.is_empty())
        .map(|record| {
            record
                .split(',')
                .map(|value| value.parse().map_err(|_| invalid()))
                .collect()
        })
}

fn id(value: i64) -> Result<i32, ApiError> {
    i32::try_from(value).map_err(|_| invalid())
}

/// Undo the delta encoding: each value is `step * base + flag`.
fn decode_steps(values: &[i64], base: i64) -> Result<Vec<(i32, i64)>, ApiError> {
    let mut current = 0_i64;
    values
        .iter()
        .map(|value| {
            current = current
                .checked_add(value.div_euclid(base))
                .ok_or_else(invalid)?;
            Ok((id(current)?, value.rem_euclid(base)))
        })
        .collect()
}

/// Rebuild the reading inputs from one compact snapshot.
pub(crate) fn assemble_compact(compact: CompactSnapshot) -> Result<OptionInputs, ApiError> {
    let mut dates: HashMap<i32, (Option<String>, Option<String>)> = compact
        .release_dates
        .into_iter()
        .map(|(issue, reader, provider)| (issue, (reader, provider)))
        .collect();
    let (mut threads, mut issues) = (vec![], vec![]);
    for (status, encoded) in &compact.threads {
        for record in records(encoded) {
            let record = record?;
            let [thread_id, queue_position, steps @ ..] = record.as_slice() else {
                return Err(invalid());
            };
            let thread_id = id(*thread_id)?;
            threads.push(ThreadRow {
                id: thread_id,
                status: status.clone(),
                title: String::new(),
                next_unread_issue_id: None,
                is_blocked: false,
                queue_position: id(*queue_position)?,
            });
            for (position, (issue_id, flag)) in (1_i32..).zip(decode_steps(steps, 4)?) {
                let (on_sale_date, provider_on_sale_date) =
                    dates.remove(&issue_id).unwrap_or_default();
                issues.push(IssueRow {
                    id: issue_id,
                    thread_id,
                    // Only the order inside one series matters to the rules.
                    position,
                    status: match flag {
                        0 => "unread",
                        1 => "read",
                        _ => "other",
                    }
                    .to_string(),
                    issue_number: String::new(),
                    on_sale_date,
                    provider_on_sale_date,
                });
            }
        }
    }
    threads.sort_unstable_by_key(|thread| thread.id);
    issues.sort_unstable_by_key(|issue| (issue.thread_id, issue.position));

    let gates: HashMap<(i32, i32), String> = compact
        .gates
        .into_iter()
        .map(|(list, issue, gate)| ((list, issue), gate))
        .collect();
    let dangling: HashMap<(i32, i32), i32> = compact
        .dangling_entries
        .into_iter()
        .map(|(list, issue, entry)| ((list, issue), entry))
        .collect();
    let (mut lists, mut entries) = (vec![], vec![]);
    for (list_id, mode, encoded) in compact.lists {
        for record in records(&encoded) {
            for (issue_id, skipped) in decode_steps(&record?, 2)? {
                let key = (list_id, issue_id);
                entries.push(EntryRow {
                    // Assembly reads the id only to name a dangling entry.
                    id: dangling.get(&key).copied().unwrap_or_default(),
                    list_id,
                    issue_id,
                    gate: gates
                        .get(&key)
                        .cloned()
                        .unwrap_or_else(|| "none".to_string()),
                    skipped: skipped == 1,
                });
            }
        }
        lists.push(ListRow {
            id: list_id,
            mode,
            name: String::new(),
        });
    }

    let prerequisites = records(&compact.prerequisites)
        .map(|record| {
            let [prerequisite_id, source, target, has_origin] = record?[..] else {
                return Err(invalid());
            };
            Ok(PrerequisiteRow {
                id: id(prerequisite_id)?,
                source_issue_id: id(source)?,
                target_issue_id: id(target)?,
                origin: (has_origin == 1).then(|| "reader".to_string()),
                classification: None,
                provenance: None,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;

    let mut tag_hits = vec![];
    for (target_type, target_id, tag_id) in compact.tag_hits {
        let mut hit = |issue_id| tag_hits.push(RollFilterIssueTagHitRow { issue_id, tag_id });
        match target_type.as_str() {
            "Issue" => hit(target_id),
            "Thread" => issues
                .iter()
                .filter(|issue| issue.thread_id == target_id)
                .for_each(|issue| hit(issue.id)),
            "ReadingList" => entries
                .iter()
                .filter(|entry| entry.list_id == target_id)
                .for_each(|entry| hit(entry.issue_id)),
            _ => return Err(invalid()),
        }
    }

    assemble_snapshot(SnapshotRows {
        threads,
        issues,
        lists,
        entries,
        prerequisites,
        evidence: compact
            .evidence
            .into_iter()
            .map(
                |(thread_id, provider, external_id, entity_type)| VolumeEvidenceRow {
                    thread_id,
                    provider,
                    external_id,
                    entity_type,
                },
            )
            .collect(),
        overlaps: compact.overlaps,
        exclusions: compact.exclusions,
        issue_volumes: compact
            .issue_volumes
            .into_iter()
            .map(|(issue_id, provider, external_id)| IssueVolumeRow {
                issue_id,
                provider,
                external_id,
            })
            .collect(),
        roll_tag_filter: compact.roll_tag_filter,
        roll_filter_issue_tag_hits: tag_hits,
        snapshot_counts: Some(compact.snapshot_counts),
        release_context: Some(compact.release_context),
    })
}
