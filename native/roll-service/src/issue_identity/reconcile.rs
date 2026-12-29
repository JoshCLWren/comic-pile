use super::*;

pub(crate) async fn reconcile_entries_for_adoption<E: DbExec>(
    tx: &E,
    user_id: i32,
    list_meta: &CblListMeta,
) -> Result<Vec<serde_json::Map<String, JsonValue>>, ApiError> {
    reconcile_entries_impl(tx, user_id, list_meta, None).await
}

/// Reconcile only the requested source positions. Read-only preview callers use
/// this variant so a short selection from a long list cannot fan out per-entry
/// lookups across every row in the source list (#5342 review).
pub(crate) async fn reconcile_entries_for_adoption_positions<E: DbExec>(
    tx: &E,
    user_id: i32,
    list_meta: &CblListMeta,
    positions: &[i64],
) -> Result<Vec<serde_json::Map<String, JsonValue>>, ApiError> {
    // `cbl_source_entries.position` is int4; out-of-domain positions match no
    // row and are reported as unknown by the caller's own position validation.
    let positions: Vec<i32> = positions
        .iter()
        .filter_map(|position| i32::try_from(*position).ok())
        .collect();
    if positions.is_empty() {
        return Ok(Vec::new());
    }
    reconcile_entries_impl(tx, user_id, list_meta, Some(&positions)).await
}

/// One owned issue confirmed against a ComicVine issue identity.
#[derive(Clone)]
pub struct ConfirmedOwnedIssue {
    pub id: i32,
    pub status: Option<String>,
    pub read_at: Option<String>,
}

/// Owner-scoped identity lookups for a whole source list, loaded in a fixed
/// number of `= ANY($1)` statements.
///
/// The original reconciler issued an `external_identities` lookup, a confirmed
/// mapping lookup and (for fallback matches) two more lookups *per source
/// entry*. A 228-position Alpha Flight import therefore issued hundreds of
/// statements inside the adoption transaction and lost the client's HTTP
/// budget (#5522). Every field below is populated with one bounded query over
/// the whole list, so preview and commit share a statement count that does not
/// grow with the number of positions.
/// Measured round-trip budget for reconciling one whole CBL source list
/// (#7109): one statement for the source entries, up to two for the scoped
/// owned-issue fallback index (title/number scope plus confirmed-series
/// scope; either may be empty and skipped), up to three for the
/// confirmed-series candidate expansion, up to four for the identity index,
/// and up to nine for collection-guard state (an entitled reader with no
/// exclusions short-circuits after the first guard query). The budget is a
/// constant, not a function of the entry count or the reader's library size:
/// the DB-backed counting tests assert the same bound at 234 and 2000
/// entries, so adding entries or library rows can never silently reintroduce
/// per-entry SQL or a whole-library transfer.
// Enforced by the DB-backed counting tests; production code never reads the
// budgets back, so they are dead in non-test builds by design.
#[allow(dead_code)]
pub(crate) const ADOPTION_RECONCILE_MAX_STATEMENTS: usize = 25;

/// Measured round-trip budget for materializing one adoption (#7109),
/// asserted by the existing counting test at 234–2000 entries. Includes the
/// single-statement catalog-row link for confirmed mappings (#8267).
#[allow(dead_code)]
pub(crate) const ADOPTION_MATERIALIZE_MAX_STATEMENTS: usize = 10;

/// Measured whole-transaction budget for one adoption commit (#7109), from
/// `START TRANSACTION` through `COMMIT`, including the reader/queue locks,
/// receipt checks, reconciliation, materialization, membership, the shared
/// definition link and the receipt write. Asserted by the DB-backed HTTP
/// tests at 234–2000 entries for fresh and warm readers, with a populated
/// owned library and with a collection-volume exclusion present, so the
/// guard-expansion statements cannot silently grow the transaction. The
/// count is a constant, not a function of the entry count or the reader's
/// library size. Raising it requires re-measuring in those tests; the budget
/// exists so a future per-entry round trip fails a test instead of a
/// production deadline. Includes the single-statement catalog-row link for
/// confirmed mappings (#8267).
#[allow(dead_code)]
pub const ADOPTION_COMMIT_MAX_STATEMENTS: usize = 50;

#[derive(Default)]
pub struct AdoptionIdentityIndex {
    /// ComicVine issue external id -> `external_identities.id`.
    pub cvid_identity_ids: std::collections::HashMap<String, i32>,
    /// Identity id -> this reader's confirmed issues (ordered by id).
    pub confirmed_owned_by_identity: std::collections::HashMap<i32, Vec<ConfirmedOwnedIssue>>,
    /// Issue id -> confirmed ComicVine external ids (title/number guard).
    pub confirmed_cvids_by_issue: std::collections::HashMap<i32, std::collections::HashSet<String>>,
    /// Thread id -> confirmed ComicVine series external ids (series guard).
    pub confirmed_series_by_thread:
        std::collections::HashMap<i32, std::collections::HashSet<String>>,
}

pub(super) async fn load_adoption_identity_index<E: DbExec>(
    tx: &E,
    user_id: i32,
    cvids: &[String],
    candidate_issue_ids: &[i32],
    candidate_thread_ids: &[i32],
) -> Result<AdoptionIdentityIndex, ApiError> {
    let mut index = AdoptionIdentityIndex::default();
    if !cvids.is_empty() {
        let rows = tx
            .run_query(
                "SELECT external_id, id FROM external_identities WHERE provider='comicvine' AND entity_type='issue' AND external_id = ANY($1)",
                &[&cvids],
            )
            .await
            .map_err(|e| tx_db_error(e, ""))?;
        for row in rows {
            index.cvid_identity_ids.insert(row.get(0), row.get(1));
        }
        let identity_ids: Vec<i32> = index.cvid_identity_ids.values().copied().collect();
        if !identity_ids.is_empty() {
            let rows = tx
                .run_query(
                    r#"
            SELECT m.external_identity_id, i.id, i.status::text, i.read_at::text
            FROM issue_external_identity_mappings m
            JOIN issues i ON i.id = m.issue_id
            JOIN threads t ON t.id = i.thread_id
            WHERE m.external_identity_id = ANY($1) AND m.status = 'confirmed' AND t.user_id = $2
            ORDER BY i.id
            "#,
                    &[&identity_ids, &user_id],
                )
                .await
                .map_err(|e| tx_db_error(e, ""))?;
            for row in rows {
                index
                    .confirmed_owned_by_identity
                    .entry(row.get(0))
                    .or_default()
                    .push(ConfirmedOwnedIssue {
                        id: row.get(1),
                        status: row.get(2),
                        read_at: row.get(3),
                    });
            }
        }
    }
    if !candidate_issue_ids.is_empty() {
        let rows = tx
            .run_query(
                r#"
            SELECT m.issue_id, ei.external_id
            FROM issue_external_identity_mappings m
            JOIN external_identities ei ON ei.id = m.external_identity_id
            WHERE m.issue_id = ANY($1) AND m.status = 'confirmed'
              AND ei.provider = 'comicvine' AND ei.entity_type = 'issue'
            "#,
                &[&candidate_issue_ids],
            )
            .await
            .map_err(|e| tx_db_error(e, ""))?;
        for row in rows {
            index
                .confirmed_cvids_by_issue
                .entry(row.get(0))
                .or_default()
                .insert(row.get(1));
        }
    }
    if !candidate_thread_ids.is_empty() {
        let rows = tx
            .run_query(
                r#"
            SELECT tesm.thread_id, ei.external_id
            FROM thread_external_series_mappings tesm
            JOIN external_identities ei ON ei.id = tesm.external_identity_id
            WHERE tesm.thread_id = ANY($1) AND tesm.status = 'confirmed'
              AND ei.provider = 'comicvine' AND ei.entity_type = 'series'
            "#,
                &[&candidate_thread_ids],
            )
            .await
            .map_err(|e| tx_db_error(e, ""))?;
        for row in rows {
            index
                .confirmed_series_by_thread
                .entry(row.get(0))
                .or_default()
                .insert(row.get(1));
        }
    }
    Ok(index)
}

pub(super) fn no_owned_issue_resolution() -> (
    Option<i32>,
    Option<i32>,
    String,
    bool,
    Option<String>,
    Option<String>,
) {
    (
        None,
        None,
        "no_owned_issue_for_comicvine_id".to_string(),
        false,
        None,
        None,
    )
}
