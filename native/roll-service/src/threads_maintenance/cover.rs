//! Queue cover and confirmed-identity SQL fragments (#6204, #7878).
//!
//! The Queue page, its maintenance filters and the Roll snooze summaries read
//! one cover per issue from the typed `comicvine_issues` row, so they agree.

/// Exact provider CDN cover expression for the confirmed ComicVine identity in
/// scope. It reads the typed `comicvine_issues.cover_image_url` column that
/// the import fills (#7577, #7878), through the shared safe-scheme guard in
/// [`crate::issue_cover::typed_cover_sql`]. The archive `metadata_json` is
/// not read. Callers join [`TYPED_COVER_JOIN`] after `ei`.
pub fn cover_url_expression() -> String {
    crate::issue_cover::typed_cover_sql("cv.cover_image_url")
}

/// The join that [`cover_url_expression`] reads. A LEFT JOIN keeps the
/// elected mapping the same when its identity has no typed row.
pub const TYPED_COVER_JOIN: &str =
    "LEFT JOIN comicvine_issues cv ON cv.external_identity_id = ei.id";

/// Whether the issue has any confirmed provider mapping (#6345).
pub(crate) fn confirmed_identity_exists(issue_alias: &str) -> String {
    format!(
        "EXISTS( \
             SELECT 1 FROM issue_external_identity_mappings confirmed_m \
             WHERE confirmed_m.issue_id = {issue_alias}.id \
               AND confirmed_m.status = 'confirmed')"
    )
}

pub(crate) fn confirmed_issue_lateral(issue_alias: &str) -> String {
    // Existence covers every confirmed provider mapping: with mixed-volume
    // thread membership (#6345) a mapped issue is never reported as unmapped
    // merely because its identity is not a ComicVine row. The cover still comes
    // from the canonical ComicVine metadata projection, and both halves use the
    // same mapping preference as the issue card.
    format!(
        "SELECT {} AS has_confirmed_identity, \
         (SELECT {} \
          FROM issue_external_identity_mappings m \
          JOIN external_identities ei \
            ON ei.id = m.external_identity_id \
           AND ei.entity_type = 'issue' \
           AND lower(ei.provider) IN ('comicvine', 'comic_vine') \
          {TYPED_COVER_JOIN} \
          WHERE m.issue_id = {issue_alias}.id AND m.status = 'confirmed' \
          ORDER BY m.confidence DESC NULLS LAST, m.updated_at DESC, m.id DESC \
          LIMIT 1) AS cover_url",
        confirmed_identity_exists(issue_alias),
        cover_url_expression()
    )
}
