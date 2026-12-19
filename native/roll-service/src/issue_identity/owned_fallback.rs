use super::*;

#[derive(Clone)]
pub struct OwnedIssueFallbackRow {
    pub id: i32,
    pub status: Option<String>,
    pub read_at: Option<String>,
    pub thread_id: i32,
    pub series_norm: String,
    pub issue_norm: String,
}

/// Preloaded owned-issue index for title/number fallback matching.
/// Loading this once per reconciliation avoids repeating a whole-library scan
/// for every unresolved entry (no SQL in row loops).
///
/// Rows stay in load order in `rows`; the two maps index into it so resolving
/// one entry visits only its candidate rows (#7109). Before indexing, every
/// fallback scan walked the reader's entire library, so reconciliation cost
/// grew with entries × library size even though the statement count was
/// already bounded.
pub struct OwnedIssueFallbackIndex {
    pub rows: Vec<OwnedIssueFallbackRow>,
    pub(super) by_series_issue: std::collections::HashMap<(String, String), Vec<usize>>,
    pub(super) by_thread: std::collections::HashMap<i32, Vec<usize>>,
}

impl OwnedIssueFallbackIndex {
    /// Owned rows whose normalized series title and issue number both match.
    pub(super) fn matches_for(
        &self,
        series_norm: &str,
        issue_norm: &str,
    ) -> impl Iterator<Item = &OwnedIssueFallbackRow> {
        self.by_series_issue
            .get(&(series_norm.to_owned(), issue_norm.to_owned()))
            .into_iter()
            .flatten()
            .map(move |&idx| &self.rows[idx])
    }

    pub fn from_rows(rows: Vec<OwnedIssueFallbackRow>) -> Self {
        let mut by_series_issue: std::collections::HashMap<(String, String), Vec<usize>> =
            std::collections::HashMap::new();
        let mut by_thread: std::collections::HashMap<i32, Vec<usize>> =
            std::collections::HashMap::new();
        for (idx, row) in rows.iter().enumerate() {
            by_series_issue
                .entry((row.series_norm.clone(), row.issue_norm.clone()))
                .or_default()
                .push(idx);
            by_thread.entry(row.thread_id).or_default().push(idx);
        }
        Self {
            rows,
            by_series_issue,
            by_thread,
        }
    }
}

/// Fetch coupled source keys, not whole confirmed volumes. For a non-ASCII
/// field, keep a conservative superset for that field only: the other field
/// still narrows candidates. Rust remains the exact Unicode matcher. Thus
/// transferred rows are scoped for ASCII keys, not a strict bound for every
/// possible Unicode library or for genuine duplicate candidates.
pub(super) async fn load_owned_issue_fallback_index<E: DbExec>(
    tx: &E,
    user_id: i32,
    title_keys: &[(String, String)],
    volume_keys: &[(String, String)],
) -> Result<OwnedIssueFallbackIndex, ApiError> {
    let ascii_fold = |column: &str| {
        format!(
            "translate(btrim(regexp_replace({column} COLLATE \"C\", \
             '[[:space:]]+', ' ', 'g')), \
             'ABCDEFGHIJKLMNOPQRSTUVWXYZ', 'abcdefghijklmnopqrstuvwxyz')"
        )
    };
    let title_sql = format!(
        "regexp_replace({}, ' \\([0-9][0-9][0-9][0-9]\\)$', '')",
        ascii_fold("t.title")
    );
    let issue_sql = ascii_fold("i.issue_number");
    // Compute each ASCII title once per owned thread and use independent
    // hashed membership lookups. A correlated OR over every requested key
    // would repeat title/number normalization for every issue/key pair.
    let title_rows = if title_keys.is_empty() {
        Vec::new()
    } else {
        let (titles, numbers): (Vec<_>, Vec<_>) = title_keys.iter().cloned().unzip();
        tx.run_query(
            &format!(
                r#"
        WITH wanted AS MATERIALIZED (
            SELECT * FROM unnest($2::text[], $3::text[]) AS keys(title, number)
        ), owned_threads AS MATERIALIZED (
            SELECT t.id, t.title,
                   CASE WHEN length(t.title) = octet_length(t.title) THEN {title_sql} END AS title_key
            FROM threads t WHERE t.user_id = $1
        )
        SELECT i.id, i.status::text, i.read_at::text, i.thread_id, t.title, i.issue_number
        FROM issues i JOIN owned_threads t ON t.id = i.thread_id
        WHERE CASE
          WHEN t.title_key IS NULL AND length(i.issue_number) <> octet_length(i.issue_number)
              THEN EXISTS (SELECT 1 FROM wanted)
          WHEN t.title_key IS NULL THEN {issue_sql} IN (SELECT number FROM wanted)
          WHEN length(i.issue_number) <> octet_length(i.issue_number) THEN t.title_key IN (SELECT title FROM wanted)
          ELSE (t.title_key, {issue_sql}) IN (SELECT title, number FROM wanted)
        END
        "#
            ),
            &[&user_id, &titles, &numbers],
        )
        .await
        .map_err(|e| tx_db_error(e, ""))?
    };
    let volume_rows = if volume_keys.is_empty() {
        Vec::new()
    } else {
        let (volumes, numbers): (Vec<_>, Vec<_>) = volume_keys.iter().cloned().unzip();
        tx.run_query(
            &format!(
                r#"
        WITH wanted AS MATERIALIZED (
            SELECT * FROM unnest($2::text[], $3::text[]) AS keys(volume, number)
        )
        SELECT i.id, i.status::text, i.read_at::text, i.thread_id, t.title,
               i.issue_number, e.external_id
        FROM issues i
        JOIN threads t ON t.id = i.thread_id
        JOIN thread_external_series_mappings m
          ON m.thread_id = t.id AND m.status = 'confirmed'
        JOIN external_identities e ON e.id = m.external_identity_id
        WHERE t.user_id = $1
          AND e.provider = 'comicvine' AND e.entity_type = 'series'
          AND e.external_id IN (SELECT volume FROM wanted)
          AND CASE
              WHEN length(i.issue_number) <> octet_length(i.issue_number) THEN TRUE
              ELSE (e.external_id, {issue_sql}) IN (SELECT volume, number FROM wanted)
          END
        "#
            ),
            &[&user_id, &volumes, &numbers],
        )
        .await
        .map_err(|e| tx_db_error(e, ""))?
    };
    // Observe transfer before Rust filtering or deduplication. No row content
    // or owner identifiers are logged.
    tracing::debug!(
        target: "comicpile::adoption_fallback_rows",
        title_rows = title_rows.len(),
        volume_rows = volume_rows.len(),
        "adoption fallback query results before filtering"
    );
    let mut out = Vec::new();
    for (raw, by_volume) in title_rows
        .iter()
        .map(|row| (row, false))
        .chain(volume_rows.iter().map(|row| (row, true)))
    {
        let title: String = raw.get(4);
        let number: String = raw.get(5);
        let series_norm = normalize_series_title_for_match(&title);
        let issue_norm = normalize_title_number(&number);
        let matched = if by_volume {
            let volume: String = raw.get(6);
            volume_keys
                .binary_search(&(volume, issue_norm.clone()))
                .is_ok()
        } else {
            title_keys
                .binary_search(&(series_norm.clone(), issue_norm.clone()))
                .is_ok()
        };
        if matched {
            out.push(OwnedIssueFallbackRow {
                id: raw.get(0),
                status: raw.get(1),
                read_at: raw.get(2),
                thread_id: raw.get(3),
                series_norm,
                issue_norm,
            });
        }
    }
    // Keep unique vs. ambiguous resolution semantics when both scopes match.
    out.sort_unstable_by_key(|row| row.id);
    out.dedup_by_key(|row| row.id);
    Ok(OwnedIssueFallbackIndex::from_rows(out))
}

/// Whether this reader already has a live Reading List adopted from `list_id`.
///
/// The durable source link (#4022) is the adoption identity. A link whose
/// canonical list was deleted is not an adoption: the reader must be able to
/// add the source again after that deletion.
pub(super) async fn source_already_adopted_tx(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    list_id: i32,
) -> Result<bool, ApiError> {
    let row = tx
        .run_query_opt(
            "SELECT 1 FROM custom_cbl_source_links sl
             JOIN custom_cbl_lists l
               ON l.id = sl.custom_cbl_list_id AND l.user_id = sl.user_id
             WHERE sl.user_id = $1 AND sl.cbl_source_list_id = $2",
            &[&user_id, &list_id],
        )
        .await
        .map_err(|e| tx_db_error(e, "lookup adopted source"))?;
    Ok(row.is_some())
}

pub(super) struct AdoptionMaterializeCtx<'a> {
    pub(super) user_id: i32,
    pub(super) planned: &'a [serde_json::Map<String, JsonValue>],
    pub(super) series_overrides: &'a std::collections::HashMap<String, bool>,
    pub(super) previous_source_issue_ids: &'a [i32],
}

#[derive(Default)]
pub(super) struct MaterializedAdoption {
    pub(super) reused_positions: Vec<i32>,
    pub(super) created_positions: Vec<i32>,
    pub(super) excluded_positions: Vec<i32>,
    pub(super) unresolved_positions: Vec<i32>,
    pub(super) adopted_issue_ids: Vec<i32>,
    pub(super) created_artifacts: adoption_provenance::CreatedArtifacts,
}
