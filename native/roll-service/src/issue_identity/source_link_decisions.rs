//! Typed adoption decisions for `custom_cbl_source_links` (#7650).
//!
//! `selections_json` and `overlap_decisions_json` stay dual-written until the
//! drop step (#7661), but no read in this service touches them: the documents
//! the wire contract returns are rebuilt from these typed rows.

use super::*;
use crate::issue_identity::adoption_provenance::CreatedArtifacts;
use tokio_postgres::Transaction;

/// Everything one adoption commit persists about its source link.
pub(super) struct SourceLinkCommit<'a> {
    pub(super) user_id: i32,
    pub(super) list_id: i32,
    pub(super) canonical_list_id: i32,
    pub(super) revision_sha: &'a str,
    pub(super) content_hash: &'a str,
    pub(super) list_version: i32,
    pub(super) entry_decisions: &'a HashMap<i32, String>,
    pub(super) series_decisions: &'a HashMap<String, String>,
    pub(super) series_overrides: &'a HashMap<i32, String>,
    pub(super) adopted_issue_ids: &'a [i32],
    pub(super) created_artifacts: &'a CreatedArtifacts,
    pub(super) overlap_decisions: &'a JsonValue,
}

pub(super) enum SourceLinkWriteError {
    /// The request carries overlap answers the typed contract cannot hold.
    Overlap(String),
    Db(tokio_postgres::Error),
}

/// Parse one JSON document reconstructed by the typed read path.
pub(super) fn parse_json_text(text: Option<String>) -> Option<JsonValue> {
    text.and_then(|text| serde_json::from_str(&text).ok())
}

/// The committed `[{overlap_id, choice}]` array as ordered typed pairs.
///
/// The preview only offers the two known choices and answers one overlap once,
/// so anything else is rejected here instead of silently diverging from the
/// dual-written JSON.
pub(super) fn overlap_decision_rows(value: &JsonValue) -> Result<Vec<(String, String)>, String> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let Some(items) = value.as_array() else {
        return Err("overlap_decisions must be an array".to_string());
    };
    let mut seen = std::collections::HashSet::new();
    let mut rows = Vec::with_capacity(items.len());
    for item in items {
        let overlap_id = item
            .get("overlap_id")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| "overlap_decisions entries need a string overlap_id".to_string())?;
        let choice = item
            .get("choice")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| "overlap_decisions entries need a string choice".to_string())?;
        if !matches!(choice, "protect_order" | "continue_series") {
            return Err(format!("unknown overlap choice {choice}"));
        }
        if !seen.insert(overlap_id) {
            return Err(format!("overlap {overlap_id} was answered more than once"));
        }
        rows.push((overlap_id.to_string(), choice.to_string()));
    }
    Ok(rows)
}

fn entry_rows(decisions: &HashMap<i32, String>) -> (Vec<i32>, Vec<String>) {
    decisions
        .iter()
        .map(|(key, decision)| (*key, decision.clone()))
        .unzip()
}

fn series_rows(decisions: &HashMap<String, String>) -> (Vec<String>, Vec<String>) {
    decisions
        .iter()
        .map(|(key, decision)| (key.clone(), decision.clone()))
        .unzip()
}

fn override_rows(decisions: &HashMap<i32, String>) -> (Vec<i32>, Vec<String>) {
    decisions
        .iter()
        .map(|(key, decision)| (*key, decision.clone()))
        .unzip()
}

/// Upsert the source link (JSON dual write), then replace its typed mirror.
///
/// The caller already holds the source-link row lock, so delete + insert is the
/// exact final state (no stale decision survives an update) and is atomic with
/// the JSON write in the same transaction. Returns the document the wire
/// contract projects and the linked Reading List id.
pub(super) async fn commit_source_link(
    tx: &Transaction<'_>,
    commit: &SourceLinkCommit<'_>,
) -> Result<(JsonValue, i32), SourceLinkWriteError> {
    let overlap_rows =
        overlap_decision_rows(commit.overlap_decisions).map_err(SourceLinkWriteError::Overlap)?;
    let selections = serde_json::json!({
        "entry_decisions": commit.entry_decisions,
        "series_decisions": commit.series_decisions,
        "series_overrides": commit.series_overrides,
        "adopted_issue_ids": commit.adopted_issue_ids,
        "created_artifacts": commit.created_artifacts,
    });

    // The link's list ID is immutable on conflict: a concurrent or stale write
    // can never silently re-point this source at another Reading List. The
    // reader-row lock above serializes adoption writers, so the returned ID
    // must be the one this transaction already reconciled. The typed children
    // are cleared in this same statement (data-modifying CTEs run to
    // completion even though the final SELECT reads only `link`); the refill
    // below is then conflict-free because every old row is already gone.
    let row = tx
        .query_one(
            "WITH link AS (
               INSERT INTO custom_cbl_source_links
                 (user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha,
                  source_content_hash, list_version, selections_json, overlap_decisions_json,
                  created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,NOW(),NOW())
               ON CONFLICT (user_id, cbl_source_list_id)
               DO UPDATE SET
                  source_revision_sha = EXCLUDED.source_revision_sha,
                  source_content_hash = EXCLUDED.source_content_hash,
                  list_version = EXCLUDED.list_version,
                  selections_json = EXCLUDED.selections_json,
                  overlap_decisions_json = EXCLUDED.overlap_decisions_json,
                  updated_at = NOW()
               RETURNING id, custom_cbl_list_id
             ),
             cleared_entries AS (
               DELETE FROM public.cbl_source_link_entry_decisions
               WHERE link_id IN (SELECT id FROM link)
             ),
             cleared_series AS (
               DELETE FROM public.cbl_source_link_series_decisions
               WHERE link_id IN (SELECT id FROM link)
             ),
             cleared_overrides AS (
               DELETE FROM public.cbl_source_link_series_overrides
               WHERE link_id IN (SELECT id FROM link)
             ),
             cleared_adopted AS (
               DELETE FROM public.cbl_source_link_adopted_issues
               WHERE link_id IN (SELECT id FROM link)
             ),
             cleared_created_issues AS (
               DELETE FROM public.cbl_source_link_created_issues
               WHERE link_id IN (SELECT id FROM link)
             ),
             cleared_created_threads AS (
               DELETE FROM public.cbl_source_link_created_threads
               WHERE link_id IN (SELECT id FROM link)
             ),
             cleared_overlap AS (
               DELETE FROM public.cbl_source_link_overlap_decisions
               WHERE link_id IN (SELECT id FROM link)
             )
             SELECT id, custom_cbl_list_id FROM link",
            &[
                &commit.user_id,
                &commit.list_id,
                &commit.canonical_list_id,
                &commit.revision_sha,
                &commit.content_hash,
                &commit.list_version,
                &selections,
                &commit.overlap_decisions,
            ],
        )
        .await
        .map_err(SourceLinkWriteError::Db)?;
    let link_id: i32 = row.get(0);
    let linked_list_id: i32 = row.get(1);

    // Record that this commit writes every decision key, so the read path
    // reproduces this exact document instead of treating an empty list as an
    // absent legacy payload. Same transaction and row lock as the JSON write.
    tx.execute(
        "INSERT INTO public.cbl_source_link_decision_documents
           (link_id, has_selections, selections_entry_decisions,
            selections_series_decisions, selections_series_overrides,
            selections_adopted_issue_ids, selections_created_artifacts,
            created_artifacts_issue_ids, created_artifacts_thread_ids,
            has_overlap_decisions)
         VALUES ($1, TRUE, TRUE, TRUE, TRUE, TRUE, TRUE, TRUE, TRUE, TRUE)
         ON CONFLICT (link_id) DO UPDATE SET
            has_selections = EXCLUDED.has_selections,
            selections_entry_decisions = EXCLUDED.selections_entry_decisions,
            selections_series_decisions = EXCLUDED.selections_series_decisions,
            selections_series_overrides = EXCLUDED.selections_series_overrides,
            selections_adopted_issue_ids = EXCLUDED.selections_adopted_issue_ids,
            selections_created_artifacts = EXCLUDED.selections_created_artifacts,
            created_artifacts_issue_ids = EXCLUDED.created_artifacts_issue_ids,
            created_artifacts_thread_ids = EXCLUDED.created_artifacts_thread_ids,
            has_overlap_decisions = EXCLUDED.has_overlap_decisions",
        &[&link_id],
    )
    .await
    .map_err(SourceLinkWriteError::Db)?;

    let (entry_keys, entry_values) = entry_rows(commit.entry_decisions);
    let (series_keys, series_values) = series_rows(commit.series_decisions);
    let (override_keys, override_values) = override_rows(commit.series_overrides);
    let overlap_ids: Vec<String> = overlap_rows
        .iter()
        .map(|(overlap_id, _)| overlap_id.clone())
        .collect();
    let choices: Vec<String> = overlap_rows
        .iter()
        .map(|(_, choice)| choice.clone())
        .collect();

    if !(entry_keys.is_empty()
        && series_keys.is_empty()
        && override_keys.is_empty()
        && commit.adopted_issue_ids.is_empty()
        && commit.created_artifacts.issue_ids.is_empty()
        && commit.created_artifacts.thread_ids.is_empty()
        && overlap_ids.is_empty())
    {
        // One statement for every typed child. The previous statement removed
        // all of this link's typed rows, so these inserts cannot conflict; an
        // empty array simply inserts no rows.
        tx.execute(
            "WITH
               entry AS (
                 INSERT INTO public.cbl_source_link_entry_decisions (link_id, entry_key, decision)
                 SELECT $1, rows.key, rows.decision
                 FROM unnest($2::integer[], $3::text[]) AS rows(key, decision)
               ),
               series AS (
                 INSERT INTO public.cbl_source_link_series_decisions (link_id, series_key, decision)
                 SELECT $1, rows.key, rows.decision
                 FROM unnest($4::text[], $5::text[]) AS rows(key, decision)
               ),
               overrides AS (
                 INSERT INTO public.cbl_source_link_series_overrides (link_id, cbl_position, decision)
                 SELECT $1, rows.key, rows.decision
                 FROM unnest($6::integer[], $7::text[]) AS rows(key, decision)
               ),
               adopted AS (
                 INSERT INTO public.cbl_source_link_adopted_issues (link_id, ordinal, issue_id)
                 SELECT $1, (rows.ordinality - 1)::integer, rows.issue_id
                 FROM unnest($8::integer[]) WITH ORDINALITY AS rows(issue_id, ordinality)
               ),
               created_issues AS (
                 INSERT INTO public.cbl_source_link_created_issues (link_id, issue_id)
                 SELECT $1, rows.issue_id
                 FROM unnest($9::integer[]) AS rows(issue_id)
               ),
               created_threads AS (
                 INSERT INTO public.cbl_source_link_created_threads (link_id, thread_id)
                 SELECT $1, rows.thread_id
                 FROM unnest($10::integer[]) AS rows(thread_id)
               ),
               overlap AS (
                 INSERT INTO public.cbl_source_link_overlap_decisions
                   (link_id, ordinal, overlap_id, choice)
                 SELECT $1, (rows.ordinality - 1)::integer, rows.overlap_id, rows.choice
                 FROM unnest($11::text[], $12::text[])
                      WITH ORDINALITY AS rows(overlap_id, choice, ordinality)
               )
             SELECT 1",
            &[
                &link_id,
                &entry_keys,
                &entry_values,
                &series_keys,
                &series_values,
                &override_keys,
                &override_values,
                &commit.adopted_issue_ids,
                &commit.created_artifacts.issue_ids,
                &commit.created_artifacts.thread_ids,
                &overlap_ids,
                &choices,
            ],
        )
        .await
        .map_err(SourceLinkWriteError::Db)?;
    }

    Ok((selections, linked_list_id))
}
