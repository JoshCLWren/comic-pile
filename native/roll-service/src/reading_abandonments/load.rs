use super::scope::*;
use crate::{db, ApiError};
use std::collections::{BTreeMap, BTreeSet};

use super::{bad, ReadingAbandonmentAffectedList, ReadingAbandonmentScopeRequest};

type ExclusionRow = (Option<String>, Option<String>, Option<i32>, Option<i32>);

pub(crate) async fn load_scope(
    tx: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
    req: &ReadingAbandonmentScopeRequest,
    lock: bool,
) -> Result<Scope, ApiError> {
    let mode = req.mode.as_str();
    if !matches!(mode, "series" | "whole_list" | "branch") {
        return Err(bad("mode must be series, whole_list, or branch"));
    }
    let (list_id, list_name, list_mode) = if mode == "series" {
        (None, None, String::new())
    } else {
        let list_id = validate_positive(req.list_id, "list_id")?;
        let row = tx
            .query_opt(
                "SELECT name, mode FROM custom_cbl_lists WHERE id = $1 AND user_id = $2",
                &[&list_id, &user_id],
            )
            .await
            .map_err(db::query_error)?;
        let row = row.ok_or_else(|| ApiError::NotFound("Reading List not found".to_string()))?;
        (
            Some(list_id),
            Some(row.get::<_, String>(0)),
            row.get::<_, String>(1),
        )
    };

    let (candidate_threads, mut selected_issues): (BTreeSet<i32>, BTreeSet<i32>) =
        if mode == "series" {
            let thread_id = validate_positive(req.thread_id, "thread_id")?;
            let row = tx
                .query_opt(
                    "SELECT title FROM threads WHERE id = $1 AND user_id = $2",
                    &[&thread_id, &user_id],
                )
                .await
                .map_err(db::query_error)?;
            if row.is_none() {
                return Err(ApiError::NotFound("Requested thread not found".to_string()));
            }
            (BTreeSet::from([thread_id]), BTreeSet::new())
        } else {
            let list_id =
                list_id.ok_or_else(|| ApiError::Internal("list mode requires list_id".into()))?;
            let rows = tx
            .query(
                "SELECT e.id, e.list_id, e.issue_id, i.thread_id, e.position, e.gate, e.skipped \
                 FROM custom_cbl_entries e JOIN issues i ON i.id = e.issue_id \
                 JOIN threads t ON t.id = i.thread_id \
                 WHERE e.list_id = $1 AND t.user_id = $2 ORDER BY e.position, e.id",
                &[&list_id, &user_id],
            )
            .await
            .map_err(db::query_error)?;
            let entries: Vec<EntryRow> = rows
                .iter()
                .map(|r| EntryRow {
                    id: r.get(0),
                    list_id: r.get(1),
                    issue_id: r.get(2),
                    thread_id: r.get(3),
                    position: r.get(4),
                    gate: r.get(5),
                    skipped: r.get(6),
                })
                .collect();
            let chosen: Vec<&EntryRow> = if mode == "whole_list" {
                entries.iter().filter(|e| !e.skipped).collect()
            } else {
                let anchor = validate_positive(req.anchor_issue_id, "anchor_issue_id")?;
                branch_selected(&entries, &list_mode, anchor)?
            };
            (
                chosen.iter().map(|e| e.thread_id).collect(),
                chosen.iter().map(|e| e.issue_id).collect(),
            )
        };

    if lock && !candidate_threads.is_empty() {
        let ids: Vec<i32> = candidate_threads.iter().copied().collect();
        tx.query(
            "SELECT id FROM threads WHERE user_id = $1 AND id = ANY($2::int[]) ORDER BY id FOR UPDATE",
            &[&user_id, &ids],
        )
        .await
        .map_err(db::query_error)?;
    }

    let candidate_ids: Vec<i32> = candidate_threads.iter().copied().collect();
    let (issues, exclusions_for_user) = if candidate_ids.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        let issue_rows = tx
            .query(
                "SELECT i.id, i.thread_id, i.status FROM issues i \
                 JOIN threads t ON t.id = i.thread_id \
                 WHERE t.user_id = $1 AND i.thread_id = ANY($2::int[]) AND i.merged_into_issue_id IS NULL",
                &[&user_id, &candidate_ids],
            )
            .await
            .map_err(db::query_error)?;
        let issues: Vec<IssueRow> = issue_rows
            .iter()
            .map(|r| IssueRow {
                id: r.get(0),
                thread_id: r.get(1),
                status: r.get(2),
            })
            .collect();
        let ex_rows = tx
            .query(
                "SELECT provider, external_volume_id, thread_id, issue_id \
                 FROM collection_exclusions WHERE user_id = $1",
                &[&user_id],
            )
            .await
            .map_err(db::query_error)?;
        let exclusions: Vec<ExclusionRow> = ex_rows
            .iter()
            .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
            .collect();
        (issues, exclusions)
    };
    let (thread_titles, thread_statuses): (BTreeMap<i32, String>, BTreeMap<i32, String>) =
        if candidate_ids.is_empty() {
            (BTreeMap::new(), BTreeMap::new())
        } else {
            let rows = tx
                .query(
                    "SELECT id, title, status FROM threads WHERE user_id = $1 AND id = ANY($2::int[])",
                    &[&user_id, &candidate_ids],
                )
                .await
                .map_err(db::query_error)?;
            (
                rows.iter()
                    .map(|r| (r.get(0), r.get::<_, String>(1)))
                    .collect(),
                rows.iter()
                    .map(|r| (r.get(0), r.get::<_, String>(2)))
                    .collect(),
            )
        };

    // whether an already-excluded volume covers the thread, and which
    // durable exclusion a series-scope stop records.
    let thread_volume = thread_volumes_of(tx, user_id, &candidate_ids).await?;
    let excluded_threads: BTreeSet<i32> = exclusions_for_user
        .iter()
        .filter_map(|(_, _, t, _)| *t)
        .collect();
    let excluded_issues: BTreeSet<i32> = exclusions_for_user
        .iter()
        .filter_map(|(_, _, _, i)| *i)
        .collect();
    let excluded_volumes: BTreeSet<String> = exclusions_for_user
        .iter()
        .filter_map(|(p, v, _, _)| match (p, v) {
            (Some(p), Some(v)) => Some(format!("{p}:{v}").to_lowercase()),
            _ => None,
        })
        .collect();
    let volume_key = |thread_id: i32| -> Option<String> {
        thread_volume
            .get(&thread_id)
            .cloned()
            .flatten()
            .map(|(p, v)| format!("{p}:{v}").to_lowercase())
    };
    let is_excluded_issue = |issue: &IssueRow| -> bool {
        excluded_issues.contains(&issue.id)
            || excluded_threads.contains(&issue.thread_id)
            || volume_key(issue.thread_id).is_some_and(|k| excluded_volumes.contains(&k))
    };
    let unread = |issue: &IssueRow| issue.status != "read" && !is_excluded_issue(issue);

    // Authoritative prerequisites touching candidate issues (reader/unknown),
    // used for branch closure and crossing-prerequisite protection.
    let candidate_issue_ids: BTreeSet<i32> = issues.iter().map(|i| i.id).collect();
    let mut prerequisites: Vec<(i32, i32)> = Vec::new();
    if !candidate_issue_ids.is_empty() {
        let ids: Vec<i32> = candidate_issue_ids.iter().copied().collect();
        let rows = tx
            .query(
                "SELECT d.source_issue_id, d.target_issue_id FROM dependencies d \
                 JOIN issues si ON si.id = d.source_issue_id \
                 JOIN issues ti ON ti.id = d.target_issue_id \
                 JOIN threads st ON st.id = si.thread_id \
                 JOIN threads tt ON tt.id = ti.thread_id \
                 WHERE st.user_id = $1 AND tt.user_id = $1 \
                   AND (d.origin IS NULL OR d.origin IN ('reader', 'unknown')) \
                   AND (si.id = ANY($2::int[]) OR ti.id = ANY($2::int[]))",
                &[&user_id, &ids],
            )
            .await
            .map_err(db::query_error)?;
        prerequisites = rows.iter().map(|r| (r.get(0), r.get(1))).collect();
    }
    if mode == "branch" {
        // Dependency closure: unread targets downstream of selected issues
        // join the branch even when they are not list entries (off-list
        // obligations). Their threads are candidates below; entry-based
        // selection for list membership itself stays gate/position based.
        let issue_status: BTreeMap<i32, &IssueRow> = issues.iter().map(|i| (i.id, i)).collect();
        loop {
            let mut changed = false;
            for (source, target) in &prerequisites {
                if selected_issues.contains(source)
                    && !selected_issues.contains(target)
                    && issue_status.get(target).is_some_and(|issue| unread(issue))
                {
                    selected_issues.insert(*target);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    // Owned entries for candidate threads across all lists.
    let all_entries: Vec<EntryRow> = if candidate_ids.is_empty() {
        Vec::new()
    } else {
        let rows = tx
            .query(
                "SELECT e.id, e.list_id, e.issue_id, i.thread_id, e.position, e.gate, e.skipped \
                 FROM custom_cbl_entries e JOIN custom_cbl_lists l ON l.id = e.list_id \
                 JOIN issues i ON i.id = e.issue_id \
                 WHERE l.user_id = $1 AND i.thread_id = ANY($2::int[]) ORDER BY e.id",
                &[&user_id, &candidate_ids],
            )
            .await
            .map_err(db::query_error)?;
        rows.iter()
            .map(|r| EntryRow {
                id: r.get(0),
                list_id: r.get(1),
                issue_id: r.get(2),
                thread_id: r.get(3),
                position: r.get(4),
                gate: r.get(5),
                skipped: r.get(6),
            })
            .collect()
    };
    let list_names: BTreeMap<i32, String> = if all_entries.is_empty() {
        BTreeMap::new()
    } else {
        let rows = tx
            .query(
                "SELECT id, name FROM custom_cbl_lists WHERE user_id = $1",
                &[&user_id],
            )
            .await
            .map_err(db::query_error)?;
        rows.iter().map(|r| (r.get(0), r.get(1))).collect()
    };

    let issue_by_id: BTreeMap<i32, &IssueRow> = issues.iter().map(|i| (i.id, i)).collect();
    let thread_status_excluded = |thread_id: i32| -> bool {
        // Re-read cheaply from excluded set / volume coverage of all issues.
        excluded_threads.contains(&thread_id)
            || volume_key(thread_id).is_some_and(|k| excluded_volumes.contains(&k))
    };

    let mut series_targets: Vec<SeriesTarget> = Vec::new();
    let mut affected: BTreeMap<i32, (String, bool, BTreeSet<i32>)> = BTreeMap::new();
    if let (Some(id), Some(name)) = (list_id, &list_name) {
        affected.insert(id, (name.clone(), true, BTreeSet::new()));
    }
    for thread_id in &candidate_threads {
        let thread_issues: Vec<&IssueRow> = issues
            .iter()
            .filter(|i| i.thread_id == *thread_id)
            .collect();
        let unread_all: Vec<i32> = thread_issues
            .iter()
            .filter(|i| unread(i))
            .map(|i| i.id)
            .collect();
        let selected_unread: Vec<i32> = if mode == "series" {
            unread_all.clone()
        } else {
            unread_all
                .iter()
                .copied()
                .filter(|id| selected_issues.contains(id))
                .collect()
        };
        if selected_unread.is_empty() {
            // An unmigrated series has no issue rows yet but is still an
            // exact, stoppable Queue target (volume/thread exclusion).
            if mode == "series"
                && thread_issues.is_empty()
                && thread_statuses.get(thread_id).is_some_and(|s| s == "active")
            {
                series_targets.push(SeriesTarget {
                    thread_id: *thread_id,
                    title: thread_titles
                        .get(thread_id)
                        .cloned()
                        .unwrap_or_else(|| "Series".to_string()),
                    scope: "series".to_string(),
                    issue_ids: Vec::new(),
                    entry_ids_to_skip: Vec::new(),
                    protected: false,
                    shared_list_names: Vec::new(),
                });
            }
            continue;
        }
        // Shared commitments: active entries in other owned lists.
        let other_entries: Vec<&EntryRow> = all_entries
            .iter()
            .filter(|e| {
                e.thread_id == *thread_id
                    && !e.skipped
                    && Some(e.list_id) != list_id
                    && issue_by_id
                        .get(&e.issue_id)
                        .is_some_and(|issue| unread(issue))
            })
            .collect();
        let mut shared_names: Vec<String> = other_entries
            .iter()
            .filter_map(|e| list_names.get(&e.list_id).cloned())
            .collect();
        shared_names.sort();
        shared_names.dedup();
        for entry in &other_entries {
            if let Some(name) = list_names.get(&entry.list_id) {
                affected
                    .entry(entry.list_id)
                    .or_insert_with(|| (name.clone(), false, BTreeSet::new()))
                    .2
                    .insert(entry.issue_id);
            }
        }
        // Unselected unread entries of this thread in the source list mean
        // the series continues there unless the reader chose otherwise.
        let unselected_in_source = mode != "series"
            && thread_issues.iter().any(|issue| {
                unread(issue)
                    && !selected_issues.contains(&issue.id)
                    && all_entries
                        .iter()
                        .any(|e| e.issue_id == issue.id && !e.skipped && Some(e.list_id) == list_id)
            });
        // Crossing outgoing prerequisite: a selected issue blocks a retained
        // unread issue outside the selected set.
        let crossing = prerequisites.iter().any(|(source, target)| {
            let (Some(source_issue), Some(target_issue)) =
                (issue_by_id.get(source), issue_by_id.get(target))
            else {
                return false;
            };
            source_issue.thread_id == *thread_id
                && selected_unread.contains(source)
                && unread(target_issue)
                && !selected_issues.contains(target)
                && mode != "series"
        });
        let protected = mode != "series"
            && !req.include_protected_series
            && (!other_entries.is_empty() || unselected_in_source || crossing);
        let scope_kind = if protected { "issue" } else { "series" };
        let issue_ids = if protected {
            selected_unread.clone()
        } else {
            unread_all.clone()
        };
        // Entries newly skipped in the personal participation: the source
        // list (list modes) or every owned list (series mode). Read entries
        // of a whole stopped series are skipped too, so they leave the
        // normal personal sequence while history stays intact (#6735).
        let entry_ids_to_skip: Vec<i32> = all_entries
            .iter()
            .filter(|e| {
                e.thread_id == *thread_id
                    && !e.skipped
                    && (mode == "series" || Some(e.list_id) == list_id)
                    && (scope_kind == "series" || issue_ids.contains(&e.issue_id))
            })
            .map(|e| e.id)
            .collect();
        series_targets.push(SeriesTarget {
            thread_id: *thread_id,
            title: thread_titles
                .get(thread_id)
                .cloned()
                .unwrap_or_else(|| "Series".to_string()),
            scope: scope_kind.to_string(),
            issue_ids,
            entry_ids_to_skip,
            protected,
            shared_list_names: shared_names,
        });
    }

    let already_excluded = mode == "series"
        && req.thread_id.is_some_and(thread_status_excluded)
        && series_targets.is_empty();
    let hash = hash_scope(req, &series_targets);
    Ok(Scope {
        mode: mode.to_string(),
        list_id,
        list_name,
        anchor_issue_id: req.anchor_issue_id,
        hash,
        already_excluded,
        volumes: thread_volume,
        series: series_targets,
        affected_lists: affected
            .into_iter()
            .map(
                |(id, (name, is_source, shared))| ReadingAbandonmentAffectedList {
                    id,
                    name,
                    is_source,
                    shared_issue_count: shared.len() as i32,
                },
            )
            .collect(),
    })
}

pub(crate) async fn thread_volumes_of(
    tx: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
    thread_ids: &[i32],
) -> Result<BTreeMap<i32, Option<(String, String)>>, ApiError> {
    // One set-based read for every candidate thread: a thread gets a volume
    // exclusion only when exactly one confirmed volume resolves for it.
    // Unmapped or mixed-volume threads fall back to thread-scoped exclusion.
    let mut volumes: BTreeMap<i32, BTreeSet<(String, String)>> = BTreeMap::new();
    if !thread_ids.is_empty() {
        let rows = tx
            .query(
                "WITH vols AS ( \
                     SELECT m.thread_id AS thread_id, e.provider, e.external_id FROM thread_external_series_mappings m \
                     JOIN threads t ON t.id = m.thread_id \
                     JOIN external_identities e ON e.id = m.external_identity_id \
                     WHERE t.user_id = $1 AND m.thread_id = ANY($2::int[]) AND m.status = 'confirmed' \
                     UNION \
                     SELECT t.id, e.provider, e.external_id FROM threads t \
                     JOIN catalog_series s ON s.id = t.catalog_series_id \
                     JOIN external_identities e ON e.id = s.canonical_external_identity_id \
                     WHERE t.user_id = $1 AND t.id = ANY($2::int[]) AND s.canonical_external_identity_id IS NOT NULL \
                 ) SELECT thread_id, provider, external_id FROM vols \
                   WHERE provider IS NOT NULL AND external_id IS NOT NULL",
                &[&user_id, &thread_ids],
            )
            .await
            .map_err(db::query_error)?;
        for row in &rows {
            volumes
                .entry(row.get(0))
                .or_default()
                .insert((row.get(1), row.get(2)));
        }
    }
    Ok(thread_ids
        .iter()
        .map(|id| {
            let volume = volumes.get(id).and_then(|set| {
                if set.len() == 1 {
                    set.iter().next().cloned()
                } else {
                    None
                }
            });
            (*id, volume)
        })
        .collect())
}

pub(crate) async fn ensure_exclusion(
    tx: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
    provider: Option<&str>,
    volume: Option<&str>,
    thread_id: Option<i32>,
    issue_id: Option<i32>,
) -> Result<(i32, bool), ApiError> {
    let existing = tx
        .query_opt(
            "SELECT id FROM collection_exclusions WHERE user_id = $1 \
             AND (($2::text IS NOT NULL AND provider = $2 AND external_volume_id = $3) \
               OR ($4::int IS NOT NULL AND thread_id = $4) \
               OR ($5::int IS NOT NULL AND issue_id = $5)) \
             ORDER BY id LIMIT 1",
            &[&user_id, &provider, &volume, &thread_id, &issue_id],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(row) = existing {
        return Ok((row.get(0), false));
    }
    let row = tx
        .query_one(
            "INSERT INTO collection_exclusions (user_id, provider, external_volume_id, thread_id, issue_id, created_at) \
             VALUES ($1, $2, $3, $4, $5, NOW()) RETURNING id",
            &[&user_id, &provider, &volume, &thread_id, &issue_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok((row.get(0), true))
}
