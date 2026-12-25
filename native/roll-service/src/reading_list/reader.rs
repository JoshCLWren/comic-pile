//! The Reading List reader: one list with canonical availability.
use super::*;
use crate::reading_constraints::Blocker;
use reading_blocker_projection::DescribedBlockerGate;

mod order_projection;
use order_projection::{next_required_issue, ListPositions};

/// Read an owned Reading List in reader order with availability.
#[utoipa::path(
    get,
    path = "/api/v2/reading-lists/{list_id}/reader",
    tag = "reading-lists",
    params(("list_id" = i32, Path, description = "Owned Reading List identifier")),
    responses(
        (status = 200, description = "Reader with canonical availability", body = ReadingListReader),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading List not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn read_reading_list(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
) -> Result<Json<ReadingListReader>, ApiError> {
    let conn = db::checkout(&state).await?;
    let Some(row) = query_list_row(&conn, list_id, user.id()).await? else {
        return Err(ApiError::NotFound("Reading List not found".to_string()));
    };
    let entries = load_entries_conn(&conn, list_id).await?;
    drop(conn);

    let validated = option_inputs::compact::load_contained(&state, user).await?;
    let evaluated = reading_eligibility::evaluate(&validated)?;
    let inputs = validated.inputs();
    let thread_of: BTreeMap<i32, i32> = inputs
        .core
        .issues
        .iter()
        .map(|issue| (issue.id, issue.thread_id))
        .collect();
    let excluded = &inputs.excluded_issue_ids;
    let positions: ListPositions = inputs
        .lists
        .iter()
        .flat_map(|list| {
            list.entries
                .iter()
                .enumerate()
                .map(move |(rank, entry)| ((list.list_id, entry.issue_id), rank))
        })
        .collect();
    // Project each displayed frontier once and reuse its bounded explanations
    // for both name loading and serialization.
    let blocker_gates: BTreeMap<i32, Vec<DescribedBlockerGate>> = entries
        .iter()
        .filter(|entry| entry.status != "read" && !excluded.contains(&entry.issue_id))
        .filter_map(|entry| {
            evaluated
                .get(&entry.thread_id)
                .filter(|state| state.next_issue_id == Some(entry.issue_id))
                .map(|state| {
                    (
                        entry.thread_id,
                        reader_blocker_gates(&state.blockers, &positions),
                    )
                })
        })
        .collect();
    let (labels, list_names) =
        load_blocker_names(&state, user.id(), blocker_gates.values().flatten()).await?;

    let mut projected = vec![];
    for entry in entries {
        let availability;
        let mut explanation = None;
        if entry.status == "read" {
            availability = "read".into();
        } else if excluded.contains(&entry.issue_id) {
            availability = "excluded".into();
        } else if let Some(state) = evaluated.get(&entry.thread_id) {
            if entry.issue_id != state.next_issue_id.unwrap_or_default() {
                availability = "later".into();
            } else {
                availability = if state.eligible {
                    "available"
                } else {
                    "blocked"
                }
                .into();
                let mut reasons = vec![];
                let mut dependencies = vec![];
                for gate in blocker_gates.get(&entry.thread_id).into_iter().flatten() {
                    let origin = match gate.blocker.kind.as_str() {
                        "prerequisite" => {
                            if gate.blocker.origin.as_deref() == Some("reader") {
                                "Reader prerequisite".to_string()
                            } else {
                                "Converted prerequisite".to_string()
                            }
                        }
                        kind => {
                            let label = match kind {
                                "strict_order" => "Strict order",
                                "hold" => "Hold",
                                "after_previous" => "Wait for previous",
                                "reading_cycle" => "Reading constraint cycle",
                                other => other,
                            };
                            let list = gate
                                .blocker
                                .list_id
                                .and_then(|id| list_names.get(&id))
                                .map(String::as_str)
                                .unwrap_or("Reading List");
                            format!("{label} in {list}")
                        }
                    };
                    for &issue_id in &gate.described_issue_ids {
                        let (series, number) = labels
                            .get(&issue_id)
                            .cloned()
                            .unwrap_or_else(|| ("Required series".to_string(), String::new()));
                        let label = format!("{origin}: waiting on {series} #{number}");
                        reasons.push(label.clone());
                        dependencies.push(ReadingListDependency {
                            thread_id: *thread_of.get(&issue_id).unwrap_or(&0),
                            thread_title: series,
                            issue_number: number,
                            label,
                            issue_id: Some(issue_id),
                            list_id: gate.blocker.list_id,
                        });
                    }
                }
                if state.next_issue_id.is_none() {
                    reasons.push("No available unread issue".to_string());
                }
                explanation = Some(ReadingListBlockerExplanation {
                    is_blocked: !state.eligible,
                    blocking_reasons: reasons,
                    blocking_dependencies: dependencies,
                });
            }
        } else {
            availability = "inactive".into();
        }
        projected.push(ReadingListReaderEntry {
            id: entry.id,
            position: entry.position,
            issue_id: entry.issue_id,
            thread_id: entry.thread_id,
            series_name: entry.series_name,
            issue_number: entry.issue_number,
            status: entry.status,
            is_checkpoint: entry.is_checkpoint,
            gate: entry.gate,
            skipped: entry.skipped,
            checkpoint_target_issue_ids: entry.checkpoint_target_issue_ids,
            availability,
            explanation,
        });
    }
    Ok(Json(ReadingListReader {
        catalog_name: row.get(12),
        list_id: row.get(0),
        name: row.get(1),
        mode: row.get(3),
        entries: projected,
    }))
}

/// Keep the authoritative eligibility result intact. Only this reader's
/// explanation is compressed: strict-order and hold gates name the first
/// unmet issue in their own list order, not a repeated unread prefix.
/// Other gates retain their existing details. Shared deduplication still
/// avoids describing the same issue twice.
fn reader_blocker_gates(
    blockers: &[Blocker],
    positions: &ListPositions,
) -> Vec<DescribedBlockerGate> {
    let projected = blockers
        .iter()
        .map(|blocker| {
            let first = if matches!(blocker.kind.as_str(), "strict_order" | "hold") {
                blocker.list_id.and_then(|list_id| {
                    next_required_issue(list_id, &blocker.waiting_on_issue_ids, positions)
                })
            } else {
                None
            };
            match first {
                Some(issue_id) => Blocker {
                    waiting_on_issue_ids: vec![issue_id],
                    ..blocker.clone()
                },
                None => blocker.clone(),
            }
        })
        .collect();
    reading_blocker_projection::describe_blocker_gates(projected)
}

/// Series title and issue number by issue id, and list name by list id.
type BlockerNames = (BTreeMap<i32, (String, String)>, BTreeMap<i32, String>);

/// The compact snapshot carries no names, so read only the ones the blocker
/// text of these series mentions.
async fn load_blocker_names<'a>(
    state: &AppState,
    user_id: i32,
    gates: impl Iterator<Item = &'a DescribedBlockerGate>,
) -> Result<BlockerNames, ApiError> {
    let mut issue_ids = BTreeSet::new();
    let mut list_ids = BTreeSet::new();
    for gate in gates {
        issue_ids.extend(gate.described_issue_ids.iter().copied());
        list_ids.extend(gate.blocker.list_id);
    }
    if issue_ids.is_empty() && list_ids.is_empty() {
        return Ok(Default::default());
    }
    let issue_ids: Vec<i32> = issue_ids.into_iter().collect();
    let list_ids: Vec<i32> = list_ids.into_iter().collect();
    let conn = db::checkout(state).await?;
    let labels = conn
        .query(
            "SELECT i.id, t.title, i.issue_number
             FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE i.id = ANY($1) AND t.user_id = $2",
            &[&issue_ids, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let lists = conn
        .query(
            "SELECT id, name FROM custom_cbl_lists WHERE id = ANY($1) AND user_id = $2",
            &[&list_ids, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok((
        labels
            .iter()
            .map(|row| (row.get(0), (row.get(1), row.get(2))))
            .collect(),
        lists.iter().map(|row| (row.get(0), row.get(1))).collect(),
    ))
}
