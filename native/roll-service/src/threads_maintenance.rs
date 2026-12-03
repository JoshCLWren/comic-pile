//! Queue collection SQL and server-side maintenance browse filters (#6204).
//!
//! The Queue rows, their display ranks, filtered totals, series cover and the
//! per-series unmapped/missing-cover maintenance summary all derive from one
//! statement. A series qualifies for a maintenance filter when any owned issue
//! in its scope matches the issue-level predicate, so a mapped next-unread
//! issue never hides a read issue that still needs repair.

use crate::ApiError;
use serde::{Deserialize, Serialize};

/// Bounded number of affected exact issues returned per series row.
pub const MAINTENANCE_ISSUE_LIMIT: i64 = 50;

/// Issue-level maintenance browse selection for the Queue collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QueueBrowseFilter {
    #[default]
    All,
    Unmapped,
    MissingCover,
}

impl QueueBrowseFilter {
    /// Parse the `browse` query value, rejecting unknown tokens.
    pub fn parse(raw: Option<&str>) -> Result<Self, ApiError> {
        match raw.map(str::trim) {
            None | Some("") | Some("all") => Ok(Self::All),
            Some("unmapped") => Ok(Self::Unmapped),
            Some("missing_cover") => Ok(Self::MissingCover),
            Some(_) => Err(ApiError::Unprocessable(
                "browse must be one of: all, unmapped, missing_cover".to_string(),
            )),
        }
    }

    /// Stable token used in the opaque cursor and query key.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Unmapped => "unmapped",
            Self::MissingCover => "missing_cover",
        }
    }

    fn predicate(self, alias: &str) -> String {
        match self {
            Self::All => "FALSE".to_string(),
            Self::Unmapped => format!("NOT {alias}.has_confirmed_identity"),
            Self::MissingCover => format!("{alias}.cover_url IS NULL"),
        }
    }

    fn page_filter(self) -> String {
        if self == Self::All {
            return String::new();
        }
        let predicate = match self {
            Self::All => unreachable!(),
            Self::Unmapped => "confirmed.confirmed_identity_id IS NULL",
            Self::MissingCover => "confirmed.cover_url IS NULL",
        };
        format!(
            "AND EXISTS ( \
                 SELECT 1 FROM issues i \
                 LEFT JOIN LATERAL ({}) confirmed ON true \
                 WHERE i.thread_id = t.id \
                   AND i.merged_into_issue_id IS NULL \
                   AND {predicate})",
            confirmed_issue_lateral("i")
        )
    }
}

/// One affected exact issue in a series maintenance summary.
#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
pub struct ThreadMaintenanceIssue {
    pub issue_id: i32,
    pub issue_number: String,
    pub status: String,
    pub has_confirmed_identity: bool,
    pub cover_image_url: Option<String>,
}

/// Per-series issue maintenance counts and bounded direct-access issue rows.
#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
pub struct ThreadMaintenanceSummary {
    pub unmapped_issue_count: i32,
    pub mapped_missing_cover_count: i32,
    pub missing_cover_issue_count: i32,
    pub affected_issue_count: i32,
    pub affected_issues: Vec<ThreadMaintenanceIssue>,
    pub affected_issue_limit_reached: bool,
}

/// Exact provider CDN cover expression for the confirmed ComicVine identity in
/// scope. Only stored metadata is read; no image bytes or proxies are created.
pub fn cover_url_expression() -> String {
    const PATHS: &[&str] = &[
        "metadata_json->>'image_url'",
        "metadata_json->>'primary_image'",
        "metadata_json#>>'{image,original_url}'",
        "metadata_json#>>'{image,super_url}'",
        "metadata_json#>>'{image,screen_large_url}'",
        "metadata_json#>>'{image,medium_url}'",
        "metadata_json#>>'{image,screen_url}'",
        "metadata_json#>>'{image,small_url}'",
        "metadata_json#>>'{image,thumb_url}'",
        "metadata_json#>>'{image,tiny_url}'",
        "metadata_json#>>'{image,icon_url}'",
        "metadata_json#>>'{raw_provider_payload,image,original_url}'",
        "metadata_json#>>'{raw_provider_payload,image,super_url}'",
        "metadata_json#>>'{raw_provider_payload,image,screen_large_url}'",
        "metadata_json#>>'{raw_provider_payload,image,medium_url}'",
        "metadata_json#>>'{raw_provider_payload,image,screen_url}'",
        "metadata_json#>>'{raw_provider_payload,image,small_url}'",
        "metadata_json#>>'{raw_provider_payload,image,thumb_url}'",
        "metadata_json#>>'{raw_provider_payload,image,tiny_url}'",
        "metadata_json#>>'{raw_provider_payload,image,icon_url}'",
        "metadata_json#>>'{raw_provider_payload,image_url}'",
        "metadata_json#>>'{raw_provider_payload,primary_image}'",
        "metadata_json->>'cover_image_url'",
    ];
    let parts: Vec<String> = PATHS
        .iter()
        .map(|path| format!("NULLIF(BTRIM(ei.{path}), '')"))
        .collect();
    format!(
        "COALESCE(
               {}
           )",
        parts.join(
            ",
               "
        )
    )
}

fn confirmed_issue_lateral(issue_alias: &str) -> String {
    format!(
        "SELECT ei.id AS confirmed_identity_id, {} AS cover_url \
         FROM issue_external_identity_mappings m \
         JOIN external_identities ei \
           ON ei.id = m.external_identity_id \
          AND ei.entity_type = 'issue' \
          AND lower(ei.provider) IN ('comicvine', 'comic_vine') \
         WHERE m.issue_id = {issue_alias}.id AND m.status = 'confirmed' \
         ORDER BY m.confidence DESC NULLS LAST, m.updated_at DESC, m.id DESC \
         LIMIT 1",
        cover_url_expression()
    )
}

const THREADS_SQL_PREFIX: &str = r#"
WITH auth AS (
    SELECT u.id AS user_id,
           COALESCE(trunc(extract(epoch FROM u.password_changed_at))::bigint, 0) AS password_epoch,
           EXISTS(SELECT 1 FROM revoked_tokens r WHERE r.jti = $2) AS revoked
    FROM users u
    WHERE u.username = $1
    LIMIT 1
),
me AS (
    SELECT COALESCE($6::int, (SELECT user_id FROM auth WHERE NOT revoked AND password_epoch <= $3)) AS user_id
),
ranked AS (
    SELECT t.id,
           row_number() OVER (ORDER BY {blocked}, t.queue_position, t.id)::int AS display_position
    FROM threads t
    JOIN me ON t.user_id = me.user_id
    WHERE t.status = 'active'
      {queue_membership}
),
page AS (
    SELECT t.id, t.next_unread_issue_id, t.title, t.queue_position, t.status,
           t.last_activity_at, t.is_blocked, t.total_issues, t.notes, t.created_at,
           t.manual_creator_credits,
           r.display_position,
           row_number() OVER (ORDER BY {order})::int AS page_ord,
           CASE WHEN t.total_issues IS NOT NULL
                THEN (SELECT count(*)::int FROM issues i
                      WHERE i.thread_id = t.id AND i.status = 'unread')
                ELSE t.issues_remaining END AS issues_remaining,
           (SELECT i.issue_number FROM issues i WHERE i.id = t.next_unread_issue_id) AS next_issue_number
    FROM threads t
    JOIN me ON t.user_id = me.user_id
    JOIN ranked r ON r.id = t.id
    WHERE t.status = 'active'
      AND ($4 = '' OR t.title ILIKE '%' || $4 || '%')
      {browse_filter}
      {cursor}
      {queue_membership}
    ORDER BY page_ord
    LIMIT $5
),
health AS (
    SELECT p.id AS thread_id,
           COALESCE(state.tracked_issue_count, 0)::int AS tracked_issue_count,
           COALESCE(state.confirmed_issue_count, 0)::int AS confirmed_issue_count,
           COALESCE(state.needs_mapping_count, 0)::int AS needs_mapping_count,
           COALESCE(state.needs_review_count, 0)::int AS needs_review_count,
           COALESCE(state.metadata_missing_count, 0)::int AS metadata_missing_count
    FROM page p
    LEFT JOIN (
        SELECT thread_state.thread_id,
               count(*)::int AS tracked_issue_count,
               (count(*) FILTER (WHERE thread_state.confirmed_count > 0))::int
                   AS confirmed_issue_count,
               (count(*) FILTER (WHERE thread_state.confirmed_count = 0))::int
                   AS needs_mapping_count,
               (count(*) FILTER (WHERE thread_state.confirmed_count > 1))::int
                   AS needs_review_count,
               (count(*) FILTER (WHERE thread_state.metadata_missing_count > 0))::int
                   AS metadata_missing_count
        FROM (
            SELECT i.id, i.thread_id,
                   count(ei.id) AS confirmed_count,
                   count(ei.id) FILTER (
                       WHERE COALESCE(ei.metadata_json->>'issue_number', '') = ''
                          OR COALESCE(ei.metadata_json->'volume'->>'name',
                                      ei.metadata_json->>'volume_name', '') = ''
                   ) AS metadata_missing_count
            FROM issues i
            LEFT JOIN issue_external_identity_mappings m
                   ON m.issue_id = i.id AND m.status = 'confirmed'
            LEFT JOIN external_identities ei
                   ON ei.id = m.external_identity_id AND ei.provider = 'comicvine'
            WHERE i.thread_id IN (SELECT id FROM page WHERE total_issues IS NOT NULL)
            GROUP BY i.id, i.thread_id
        ) thread_state
        GROUP BY thread_state.thread_id
    ) state ON state.thread_id = p.id
    WHERE p.total_issues IS NOT NULL
),
-- One representative cover per page thread, computed set-based in one
-- statement. Each issue first takes the same mapping the issue card uses
-- (confirmed only, then confidence, updated_at and mapping id), so issue
-- actions and Queue never disagree. The thread then takes the next unread
-- issue's cover, falling back to the first covered issue by position.
-- Only ComicVine confirmed mappings expose covers, matching issue_service.rs.
issue_cover AS (
    SELECT DISTINCT ON (i.id)
           i.id AS issue_id, i.thread_id, i.position,
           {cover_url_expr}

    FROM page p
    JOIN issues i ON i.thread_id = p.id
    JOIN issue_external_identity_mappings m
        ON m.issue_id = i.id AND m.status = 'confirmed'
    JOIN external_identities ei
        ON ei.id = m.external_identity_id
       AND ei.entity_type = 'issue'
       AND lower(ei.provider) IN ('comicvine', 'comic_vine')
    ORDER BY i.id, m.confidence DESC NULLS LAST, m.updated_at DESC, m.id DESC
),
maintenance_issue AS (
    SELECT i.id AS issue_id, i.thread_id, i.position, i.issue_number,
           i.status AS issue_status,
           (ic.issue_id IS NOT NULL) AS has_confirmed_identity,
           ic.cover_url,
           row_number() OVER (
               PARTITION BY i.thread_id
               ORDER BY i.position, i.id
           ) AS issue_rank
    FROM page p
    JOIN issues i ON i.thread_id = p.id AND i.merged_into_issue_id IS NULL
    LEFT JOIN issue_cover ic ON ic.issue_id = i.id
),
maintenance AS (
    SELECT mi.thread_id,
           count(*) FILTER (
               WHERE NOT mi.has_confirmed_identity
           )::int AS unmapped_issue_count,
           count(*) FILTER (
               WHERE mi.has_confirmed_identity AND mi.cover_url IS NULL
           )::int AS mapped_missing_cover_count,
           count(*) FILTER (
               WHERE mi.cover_url IS NULL
           )::int AS missing_cover_issue_count,
           count(*) FILTER (
               WHERE {maintenance_predicate}
           )::int AS affected_issue_count,
           COALESCE(json_agg(json_build_object(
               'issue_id', mi.issue_id,
               'issue_number', mi.issue_number,
               'status', mi.issue_status,
               'has_confirmed_identity', mi.has_confirmed_identity,
               'cover_image_url', mi.cover_url
           ) ORDER BY mi.position, mi.issue_id) FILTER (
               WHERE {maintenance_predicate} AND mi.issue_rank <= 50
           ), '[]'::json) AS affected_issues
    FROM maintenance_issue mi
    GROUP BY mi.thread_id
),
series_cover AS (
    SELECT DISTINCT ON (ic.thread_id) ic.thread_id, ic.cover_url
    FROM issue_cover ic
    JOIN page p ON p.id = ic.thread_id
    WHERE ic.cover_url IS NOT NULL
    ORDER BY ic.thread_id,
             COALESCE(ic.issue_id = p.next_unread_issue_id, false) DESC,
             ic.position,
             ic.issue_id
)
SELECT json_build_object(
    'auth', (SELECT json_build_object(
        'password_epoch', password_epoch,
        'revoked', revoked
    ) FROM auth),
    'active_count', (SELECT count(*)::int FROM threads t
                     JOIN me ON t.user_id = me.user_id
                     WHERE t.status = 'active' AND t.queue_position >= 1),
    'filtered_count', (SELECT count(*)::int FROM threads t
                       JOIN me ON t.user_id = me.user_id
                       WHERE t.status = 'active' AND t.queue_position >= 1
                         AND ($4 = '' OR t.title ILIKE '%' || $4 || '%')
                         {browse_filter}),
    'list_names', COALESCE((
        SELECT json_agg(json_build_object('id', l.id, 'name', l.name) ORDER BY l.id)
        FROM custom_cbl_lists l
        JOIN me ON l.user_id = me.user_id
    ), '[]'::json),
    'rows', COALESCE((
        SELECT json_agg(json_build_object(
            'id', p.id,
            'title', p.title,
            'issues_remaining', p.issues_remaining,
            'queue_position', p.display_position,
            'stored_position', p.queue_position,
            'status', p.status,
            'last_activity_at', {activity_timestamp},
            'is_blocked', p.is_blocked,
            'total_issues', p.total_issues,
            'next_issue_number', p.next_issue_number,
            'series_cover_image_url', cov.cover_url,
            'notes', p.notes,
            'created_at', {created_timestamp},
            'manual_creator_credits', p.manual_creator_credits,
            'tags', COALESCE((
                SELECT json_agg(json_build_object(
                    'id', tg.id,
                    'name', tg.name,
                    'normalized_name', tg.normalized_name,
                    'scope', tg.scope,
                    'owner_user_id', tg.owner_user_id,
                    'color', tg.color,
                    'created_at', {tag_created_timestamp},
                    'updated_at', {tag_updated_timestamp}
                ) ORDER BY tg.scope DESC, tg.normalized_name, ta.target_type)
                FROM tag_assignments ta
                JOIN tags tg ON tg.id = ta.tag_id
                WHERE ta.target_type = 'Thread' AND ta.target_id = p.id
                  AND (tg.scope = 'global'
                       OR tg.owner_user_id = (SELECT user_id FROM me))
            ), '[]'::json),
            'series_documents', COALESCE((
                SELECT json_agg(ei.metadata_json ORDER BY m.confidence DESC NULLS LAST, ei.id)
                FROM thread_external_series_mappings m
                JOIN external_identities ei ON ei.id = m.external_identity_id
                WHERE m.thread_id = p.id AND m.status = 'confirmed'
            ), '[]'::json),
            'health', (SELECT json_build_object(
                'tracked_issue_count', h.tracked_issue_count,
                'confirmed_issue_count', h.confirmed_issue_count,
                'needs_mapping_count', h.needs_mapping_count,
                'needs_review_count', h.needs_review_count,
                'metadata_missing_count', h.metadata_missing_count
            ) FROM health h WHERE h.thread_id = p.id),
            'maintenance', (SELECT json_build_object(
                'unmapped_issue_count', m.unmapped_issue_count,
                'mapped_missing_cover_count', m.mapped_missing_cover_count,
                'missing_cover_issue_count', m.missing_cover_issue_count,
                'affected_issue_count', m.affected_issue_count,
                'affected_issues', m.affected_issues,
                'affected_issue_limit_reached', m.affected_issue_count > 50
            ) FROM maintenance m WHERE m.thread_id = p.id)
        ) ORDER BY p.page_ord)
        FROM page p
        LEFT JOIN series_cover cov ON cov.thread_id = p.id
    ), '[]'::json)
)::text
"#;

/// Queue-membership predicate shared by the list rows, their displayed
/// positions and the authoritative totals.
fn queue_membership_clause(status: &str) -> &'static str {
    if status == "active" {
        "AND t.queue_position >= 1"
    } else {
        ""
    }
}

/// Assemble the page statement from its validated fragments.
///
/// Kept pure so the membership, ordering and maintenance-filter contract can be
/// regression-tested without a database connection. `#3604` requires the
/// rendered rows, the display ranks and both totals to derive from the same
/// queue predicate; `#6204` requires the row predicate, filtered count and
/// maintenance summary to derive from the same issue-level filter.
pub fn build_threads_sql(
    status: &str,
    order: &str,
    cursor_sql: &str,
    blocked: &str,
    browse: QueueBrowseFilter,
) -> String {
    THREADS_SQL_PREFIX
        .replace("t.status = 'active'", &format!("t.status = '{status}'"))
        .replace(
            &format!("WHERE t.status = '{status}' AND t.queue_position >= 1"),
            if status == "active" {
                "WHERE t.status = 'active' AND t.queue_position >= 1"
            } else {
                "WHERE FALSE"
            },
        )
        .replace("{order}", order)
        .replace("{cursor}", cursor_sql)
        .replace("{blocked}", blocked)
        .replace("{queue_membership}", queue_membership_clause(status))
        .replace("{browse_filter}", &browse.page_filter())
        .replace("{maintenance_predicate}", &browse.predicate("mi"))
        .replace("{cover_url_expr}", &cover_url_expression())
        .replace("{activity_timestamp}", &iso_timestamp("p.last_activity_at"))
        .replace("{created_timestamp}", &iso_timestamp("p.created_at"))
        .replace("{tag_created_timestamp}", &iso_timestamp("tg.created_at"))
        .replace("{tag_updated_timestamp}", &iso_timestamp("tg.updated_at"))
}

fn iso_timestamp(column: &str) -> String {
    format!(
        "CASE WHEN {column} IS NULL THEN NULL \
         WHEN date_trunc('second', {column}) = {column} \
         THEN to_char({column} AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') \
         ELSE to_char({column} AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dump_sql_for_debug() {
        let sql = build_threads_sql("active", "t.queue_position, t.id", "", "false", QueueBrowseFilter::Unmapped);
        std::fs::write("/tmp/opencode/rendered.sql", sql).unwrap();
    }

    #[test]
    fn browse_filter_parses_only_canonical_tokens() {
        assert_eq!(
            QueueBrowseFilter::parse(None).unwrap(),
            QueueBrowseFilter::All
        );
        assert_eq!(
            QueueBrowseFilter::parse(Some("unmapped")).unwrap(),
            QueueBrowseFilter::Unmapped
        );
        assert_eq!(
            QueueBrowseFilter::parse(Some("missing_cover")).unwrap(),
            QueueBrowseFilter::MissingCover
        );
        assert_eq!(
            QueueBrowseFilter::parse(Some("missing"))
                .unwrap_err()
                .detail(),
            "browse must be one of: all, unmapped, missing_cover"
        );
    }

    #[test]
    fn missing_cover_filter_matches_unmapped_and_mapped_missing_art() {
        let sql = build_threads_sql(
            "active",
            "t.title, t.id",
            "",
            "false",
            QueueBrowseFilter::MissingCover,
        );
        // The page, filtered count and maintenance summary share the issue-level predicate.
        assert_eq!(sql.matches("confirmed.cover_url IS NULL").count(), 2);
        assert!(sql.contains("'affected_issues', m.affected_issues"));
        assert!(sql.contains("mi.cover_url IS NULL"));
        assert!(!sql.contains("{browse_filter}"));
        assert!(!sql.contains("{cover_url_expr}"));
    }

    #[test]
    fn all_filter_keeps_membership_and_summary_counts_without_affected_rows() {
        let sql = build_threads_sql(
            "active",
            "t.title, t.id",
            "",
            "false",
            QueueBrowseFilter::All,
        );
        assert!(!sql.contains("confirmed.cover_url IS NULL"));
        assert!(sql.contains("'unmapped_issue_count', m.unmapped_issue_count"));
        assert!(sql.contains("WHERE FALSE AND mi.issue_rank <= 50"));
    }

    #[test]
    fn unmapped_filter_uses_confirmed_identity_existence_not_thumbnail() {
        let sql = build_threads_sql(
            "active",
            "t.title, t.id",
            "",
            "false",
            QueueBrowseFilter::Unmapped,
        );
        assert_eq!(
            sql.matches("confirmed.confirmed_identity_id IS NULL")
                .count(),
            2
        );
        assert!(sql.contains("NOT mi.has_confirmed_identity"));
    }
}
