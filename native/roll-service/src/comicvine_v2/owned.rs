//! Owner-scoped database helpers for the v2 ComicVine routes. Split from `comicvine_v2.rs` (#7428).

use super::*;

// ---------------------------------------------------------------------------
// Owner-scoped database helpers. Every caller passes the authenticated user
// id as a bind parameter, never as interpolated SQL.
// ---------------------------------------------------------------------------

/// Python `get_owned_issue_or_404`: resolve an owned issue to its thread id
/// and title, or `404 {"detail": "Issue <id> not found"}`.
pub(super) async fn owned_issue(
    tx: &Transaction<'_>,
    user: i32,
    issue_id: i32,
) -> Result<(i32, String), ApiError> {
    let row = tx
        .query_opt(
            "SELECT t.id, t.title FROM issues i \
             JOIN threads t ON t.id = i.thread_id \
             WHERE i.id = $1 AND t.user_id = $2",
            &[&issue_id, &user],
        )
        .await
        .map_err(db::query_error)?;
    row.map(|row| (row.get::<_, i32>(0), row.get::<_, String>(1)))
        .ok_or_else(|| not_found(format!("Issue {issue_id} not found")))
}

/// Pydantic's JSON spelling of a UTC `timestamptz`: `Z` suffix, and the
/// fractional part only when the value has one (the projection the other
/// native v2 resources use, e.g. `preferences::iso_timestamp`).
pub(super) fn iso_timestamp(column: &str) -> String {
    format!(
        "CASE WHEN {column} IS NULL THEN NULL \
         WHEN date_trunc('second', {column}) = {column} \
         THEN to_char({column} AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') \
         ELSE to_char({column} AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END"
    )
}

/// Python `get_issue_identity_state`: every mapping of one owned issue,
/// ordered by the shared mapping election (#6521), split into confirmed and
/// candidate lists; an `unresolved` row only sets `has_unresolved`.
pub(super) async fn identity_state(
    tx: &Transaction<'_>,
    user: i32,
    issue_id: i32,
) -> Result<IssueIdentityResponse, ApiError> {
    let (thread_id, thread_title) = owned_issue(tx, user, issue_id).await?;
    let election = crate::mapping_election::order_by("m");
    let rows = tx
        .query(
            &format!(
                "SELECT e.id, e.provider, e.external_id, m.status, m.confidence, \
                        m.evidence_source, {} \
                 FROM issue_external_identity_mappings m \
                 JOIN external_identities e ON e.id = m.external_identity_id \
                 WHERE m.issue_id = $1 \
                 ORDER BY {election}",
                iso_timestamp("m.created_at")
            ),
            &[&issue_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut confirmed = Vec::new();
    let mut candidates = Vec::new();
    let mut has_unresolved = false;
    for row in &rows {
        let mapping = IssueIdentityMapping {
            external_identity_id: row.get(0),
            provider: row.get(1),
            comicvine_id: row.get(2),
            status: row.get(3),
            confidence: row.get(4),
            evidence_source: row.get(5),
            created_at: row.get(6),
        };
        match mapping.status.as_str() {
            "confirmed" => confirmed.push(mapping),
            "candidate" => candidates.push(mapping),
            "unresolved" => has_unresolved = true,
            _ => {}
        }
    }
    Ok(IssueIdentityResponse {
        issue_id,
        thread_id,
        thread_title,
        has_confirmed_identity: !confirmed.is_empty(),
        comicvine_issue_id: confirmed.first().map(|m| m.comicvine_id.clone()),
        confirmed_mappings: confirmed,
        candidate_mappings: candidates,
        has_unresolved,
        metadata_hydration: None,
    })
}

/// Python `list_metadata_corrections`: the active (non-reverted)
/// corrections of one owned issue, oldest first.
pub(super) async fn corrections_list(
    tx: &Transaction<'_>,
    user: i32,
    issue_id: i32,
) -> Result<MetadataCorrectionsResponse, ApiError> {
    owned_issue(tx, user, issue_id).await?;
    let rows = tx
        .query(
            &format!(
                "SELECT c.id, c.field_name, c.provider_value, c.canonical_value, \
                        c.provenance, c.created_by, {} \
                 FROM issue_metadata_corrections c \
                 JOIN issues i ON i.id = c.issue_id \
                 JOIN threads t ON t.id = i.thread_id \
                 WHERE c.issue_id = $1 AND t.user_id = $2 AND c.reverted_at IS NULL \
                 ORDER BY c.created_at ASC, c.id ASC",
                iso_timestamp("c.created_at")
            ),
            &[&issue_id, &user],
        )
        .await
        .map_err(db::query_error)?;
    let corrections = rows
        .iter()
        .map(|row| CanonicalCorrection {
            id: row.get(0),
            field_name: row.get(1),
            provider_value: row.get(2),
            canonical_value: row.get(3),
            provenance: row.get(4),
            created_by: row.get(5),
            created_at: row.get(6),
        })
        .collect();
    Ok(MetadataCorrectionsResponse {
        issue_id,
        corrections,
    })
}

/// Lock the owned issue row (`FOR UPDATE OF i`), or `404 Issue <id> not
/// found` (Python `get_owned_issue_or_404` runs before every identity write).
/// Callers hold the reader's queue lock already.
pub(super) async fn lock_owned_issue(tx: &Transaction<'_>, user: i32, issue_id: i32) -> Result<(), ApiError> {
    tx.query_opt(
        "SELECT i.id FROM issues i JOIN threads t ON t.id = i.thread_id \
         WHERE i.id = $1 AND t.user_id = $2 FOR UPDATE OF i",
        &[&issue_id, &user],
    )
    .await
    .map_err(db::query_error)?
    .map(|_| ())
    .ok_or_else(|| not_found(format!("Issue {issue_id} not found")))
}
