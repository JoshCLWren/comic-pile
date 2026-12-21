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
    // must be the one this transaction already reconciled.
    let row = tx
        .query_one(
            "INSERT INTO custom_cbl_source_links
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
             RETURNING id, custom_cbl_list_id",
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

    tx.execute(
        "WITH
           entry AS (DELETE FROM public.cbl_source_link_entry_decisions WHERE link_id = $1),
           series AS (DELETE FROM public.cbl_source_link_series_decisions WHERE link_id = $1),
           overrides AS (DELETE FROM public.cbl_source_link_series_overrides WHERE link_id = $1),
           adopted AS (DELETE FROM public.cbl_source_link_adopted_issues WHERE link_id = $1),
           created_issues AS (DELETE FROM public.cbl_source_link_created_issues WHERE link_id = $1),
           created_threads AS (DELETE FROM public.cbl_source_link_created_threads WHERE link_id = $1),
           overlap AS (DELETE FROM public.cbl_source_link_overlap_decisions WHERE link_id = $1)
         SELECT 1",
        &[&link_id],
    )
    .await
    .map_err(SourceLinkWriteError::Db)?;

    if !entry_keys.is_empty() {
        tx.execute(
            "INSERT INTO public.cbl_source_link_entry_decisions (link_id, entry_key, decision)
             SELECT $1, rows.key, rows.decision
             FROM unnest($2::integer[], $3::text[]) AS rows(key, decision)",
            &[&link_id, &entry_keys, &entry_values],
        )
        .await
        .map_err(SourceLinkWriteError::Db)?;
    }

    if !series_keys.is_empty() {
        tx.execute(
            "INSERT INTO public.cbl_source_link_series_decisions (link_id, series_key, decision)
             SELECT $1, rows.key, rows.decision
             FROM unnest($2::text[], $3::text[]) AS rows(key, decision)",
            &[&link_id, &series_keys, &series_values],
        )
        .await
        .map_err(SourceLinkWriteError::Db)?;
    }

    if !override_keys.is_empty() {
        tx.execute(
            "INSERT INTO public.cbl_source_link_series_overrides (link_id, cbl_position, decision)
             SELECT $1, rows.key, rows.decision
             FROM unnest($2::integer[], $3::text[]) AS rows(key, decision)",
            &[&link_id, &override_keys, &override_values],
        )
        .await
        .map_err(SourceLinkWriteError::Db)?;
    }

    if !commit.adopted_issue_ids.is_empty() {
        tx.execute(
            "INSERT INTO public.cbl_source_link_adopted_issues (link_id, ordinal, issue_id)
             SELECT $1, (rows.ordinality - 1)::integer, rows.issue_id
             FROM unnest($2::integer[]) WITH ORDINALITY AS rows(issue_id, ordinality)",
            &[&link_id, &commit.adopted_issue_ids],
        )
        .await
        .map_err(SourceLinkWriteError::Db)?;
    }

    if !commit.created_artifacts.issue_ids.is_empty() {
        tx.execute(
            "INSERT INTO public.cbl_source_link_created_issues (link_id, issue_id)
             SELECT $1, rows.issue_id
             FROM unnest($2::integer[]) AS rows(issue_id)",
            &[&link_id, &commit.created_artifacts.issue_ids],
        )
        .await
        .map_err(SourceLinkWriteError::Db)?;
    }

    if !commit.created_artifacts.thread_ids.is_empty() {
        tx.execute(
            "INSERT INTO public.cbl_source_link_created_threads (link_id, thread_id)
             SELECT $1, rows.thread_id
             FROM unnest($2::integer[]) AS rows(thread_id)",
            &[&link_id, &commit.created_artifacts.thread_ids],
        )
        .await
        .map_err(SourceLinkWriteError::Db)?;
    }

    if !overlap_ids.is_empty() {
        tx.execute(
            "INSERT INTO public.cbl_source_link_overlap_decisions
               (link_id, ordinal, overlap_id, choice)
             SELECT $1, (rows.ordinality - 1)::integer, rows.overlap_id, rows.choice
             FROM unnest($2::text[], $3::text[])
                  WITH ORDINALITY AS rows(overlap_id, choice, ordinality)",
            &[&link_id, &overlap_ids, &choices],
        )
        .await
        .map_err(SourceLinkWriteError::Db)?;
    }

    Ok((selections, linked_list_id))
}
