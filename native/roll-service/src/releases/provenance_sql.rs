use crate::{db, ApiError};
use deadpool_postgres::GenericClient;

use super::{full_from_row, FullRelease};

/// Typed provenance projection shared by every release row read. Each child
/// list is aggregated in position order so the legacy wire object round-trips
/// exactly; `present_keys`/`null_keys` restore absent, null and empty shapes.
const PROVENANCE_FIELDS: &str = "\
    COALESCE(rp.present_keys, ARRAY[]::text[]) AS provenance_present_keys, \
    COALESCE(rp.null_keys, ARRAY[]::text[]) AS provenance_null_keys, \
    rp.classification AS provenance_classification, \
    rp.classification_reason AS provenance_classification_reason, \
    rp.reason AS provenance_reason, \
    rp.reader_reachable AS provenance_reader_reachable, \
    rp.reader_reachable_path AS provenance_reader_reachable_path, \
    rp.user_visible_evidence AS provenance_user_visible_evidence, \
    rp.readers_benefit AS provenance_readers_benefit, \
    rp.source AS provenance_source, \
    rp.source_path AS provenance_source_path, \
    rp.source_date AS provenance_source_date, \
    rp.source_checksum AS provenance_source_checksum, \
    rp.source_order AS provenance_source_order, \
    rp.importer_version AS provenance_importer_version, \
    rp.raw_source AS provenance_raw_source, \
    rp.provenance_source_pr_number AS provenance_source_pr_number, \
    rp.provenance_source_merge_sha AS provenance_source_merge_sha, \
    rp.linked_issue AS provenance_linked_issue, \
    ARRAY(SELECT n.issue_number FROM release_inspected_issue_numbers n WHERE n.release_id = releases.id ORDER BY n.position) AS provenance_inspected_issue_numbers, \
    ARRAY(SELECT f.fence FROM release_scope_fences f WHERE f.release_id = releases.id ORDER BY f.position) AS provenance_scope_fences, \
    ARRAY(SELECT e.evidence FROM release_contradicting_evidence e WHERE e.release_id = releases.id ORDER BY e.position) AS provenance_contradicting_evidence, \
    ARRAY(SELECT l.github_issue_number FROM release_linked_issues l WHERE l.release_id = releases.id AND l.relation = 'linked' ORDER BY l.position) AS provenance_linked_issues, \
    ARRAY(SELECT l.github_issue_number FROM release_linked_issues l WHERE l.release_id = releases.id AND l.relation = 'closes' ORDER BY l.position) AS provenance_closes, \
    ARRAY(SELECT c.path FROM release_changed_files c WHERE c.release_id = releases.id ORDER BY c.position) AS provenance_changed_files, \
    ARRAY(SELECT t.term FROM release_internal_terms t WHERE t.release_id = releases.id ORDER BY t.position) AS provenance_internal_engineering_terms";

const PROVENANCE_JOIN: &str = " LEFT JOIN release_provenance rp ON rp.release_id = releases.id";

pub(super) fn full_release_select() -> String {
    format!(
        "SELECT id, source_repository, source_pr_number, source_merge_sha, \
         merged_at::text AS merged_at, released_at::text AS released_at, category, \
         title, summary, body, visibility, status, sort_order, {PROVENANCE_FIELDS}, \
         created_at::text AS created_at, updated_at::text AS updated_at \
         FROM releases{PROVENANCE_JOIN}"
    )
}

pub(super) fn minimal_release_select() -> String {
    format!(
        "SELECT id, source_repository, source_pr_number, source_merge_sha, \
         merged_at::text AS merged_at, released_at::text AS released_at, category, \
         title, summary, visibility, status, sort_order, {PROVENANCE_FIELDS}, \
         created_at::text AS created_at, updated_at::text AS updated_at \
         FROM releases{PROVENANCE_JOIN}"
    )
}

pub(super) async fn fetch_full_release<C: GenericClient>(
    client: &C,
    release_id: i32,
) -> Result<FullRelease, ApiError> {
    let sql = format!("{} WHERE releases.id = $1", full_release_select());
    let row = client
        .query_one(&sql, &[&release_id])
        .await
        .map_err(db::query_error)?;
    Ok(full_from_row(&row))
}

pub(super) fn source_lookup_sql(
    select: &str,
    source_pr_number: Option<i32>,
    source_merge_sha: Option<&str>,
) -> Option<String> {
    match (source_pr_number, source_merge_sha) {
        (Some(_), Some(_)) => Some(format!(
            "{select} WHERE source_repository = $1 AND (source_pr_number = $2 OR source_merge_sha = $3)"
        )),
        (Some(_), None) => Some(format!(
            "{select} WHERE source_repository = $1 AND source_pr_number = $2"
        )),
        (None, Some(_)) => Some(format!(
            "{select} WHERE source_repository = $1 AND source_merge_sha = $2"
        )),
        (None, None) => None,
    }
}
