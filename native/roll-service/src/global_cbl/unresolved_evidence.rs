//! Writes the typed evidence for new unresolved CBL references (#7658).
//!
//! The app no longer writes the retired evidence column on
//! `global_cbl_definition_unresolved_references`. A writer reserves the new
//! row ids, inserts the rows, and then calls this helper with each id and its
//! evidence document. The helper runs as its own statement because the
//! retiring copy trigger fires at the end of the insert statement with an
//! empty document. A later write replaces that empty copy.

use crate::{db, ApiError};
use tokio_postgres::Transaction;

/// Next id from the table's own sequence, for use in an insert that must
/// return each new id together with its evidence document.
pub(crate) const NEXT_REFERENCE_ID: &str =
    "nextval('public.global_cbl_definition_unresolved_references_id_seq')::int";

/// Stores each evidence document in the typed tables for its reference.
pub(crate) async fn record(
    tx: &Transaction<'_>,
    reference_ids: &[i32],
    documents: &[String],
) -> Result<(), ApiError> {
    if reference_ids.is_empty() {
        return Ok(());
    }
    tx.execute(
        "SELECT count(public.mapping_evidence_sync_unresolved_reference(id, doc::jsonb)) \
         FROM unnest($1::int[], $2::text[]) AS u(id, doc)",
        &[&reference_ids, &documents],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}
