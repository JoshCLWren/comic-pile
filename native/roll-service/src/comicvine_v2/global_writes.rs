//! Global canonical ComicVine issue mapping writes (#6518).
//!
//! Manual confirm, replace and remove write the shared mapping table, not only
//! the reader's personal override. Edition keys match the V15/V16 backfill, a
//! trusted confirmed row owned by another reader is never overwritten by an
//! ordinary user, and concurrent writes are serialized per edition/identity.

use crate::comicvine_global_identity::{
    comicvine_issue_identity_key, issue_edition_key_from_parts, publisher_key,
    series_edition_key_from_parts, volume_run_key,
};
use crate::{auth::identity, db, ApiError};
use serde_json::{json, Value};
use tokio_postgres::Transaction;

/// Outcome of a manual write against the global issue mapping table.
pub enum GlobalIssueWrite {
    /// The canonical row was written and the local issue now references it.
    Applied,
    /// The local issue/identity has no identifiable edition; no global row is
    /// safe to write, so only the personal mapping changes.
    Skipped,
    /// Another reader's trusted confirmed row controls this edition. The
    /// caller gets 403; the handler records the competing evidence.
    Denied(GlobalIssueConflict),
}

/// Evidence for a refused overwrite of a trusted global mapping.
pub struct GlobalIssueConflict {
    /// Canonical edition of the winning row.
    pub edition_key: String,
    /// Winning global row the competing confirmation disagrees with.
    pub winning_mapping_id: i32,
    /// Competing V12/V13 identity key.
    pub competing_identity_key: String,
    /// Competing ComicVine issue id, kept as text for the conflict row.
    pub competing_external_id: String,
}

struct IssueEdition {
    edition_key: String,
    series_edition_key: Option<String>,
    publisher_key: String,
    volume_key: String,
    issue_number_key: String,
}

struct ExistingIssueMapping {
    id: i32,
    edition_key: String,
    external_identity_id: i32,
    status: String,
    evidence_user: Option<String>,
}

fn existing_issue_mapping(row: &tokio_postgres::Row) -> ExistingIssueMapping {
    ExistingIssueMapping {
        id: row.get(0),
        edition_key: row.get(1),
        external_identity_id: row.get(2),
        status: row.get(3),
        evidence_user: row.get(4),
    }
}

const EXISTING_ISSUE_COLUMNS: &str =
    "id, edition_key, external_identity_id, status, evidence_json->>'user_id'";

/// Derive the canonical edition of a local issue. When the thread references a
/// confirmed global series mapping, its stored publisher/volume keys are the
/// canonical components the V15/V16 backfill used; otherwise fall back to the
/// issue identity's provider metadata and then the thread title, so a manual
/// write updates the row the migration already created instead of starting a
/// parallel mapping.
async fn issue_edition(
    tx: &Transaction<'_>,
    issue_id: i32,
    external_identity_id: i32,
) -> Result<Option<IssueEdition>, ApiError> {
    let row = tx
        .query_one(
            "SELECT i.issue_number, t.title, \
                    ei.metadata_json ->> 'publisher', \
                    NULLIF(ei.metadata_json ->> 'start_year', '')::int, \
                    gsm.publisher_key, gsm.volume_key \
             FROM issues i \
             JOIN threads t ON t.id = i.thread_id \
             JOIN external_identities ei ON ei.id = $2 \
             LEFT JOIN global_comicvine_series_mappings gsm \
                    ON gsm.id = t.global_series_mapping_id AND gsm.status = 'confirmed' \
             WHERE i.id = $1",
            &[&issue_id, &external_identity_id],
        )
        .await
        .map_err(db::query_error)?;
    let issue_number: String = row.get(0);
    let volume_name: String = row.get(1);
    let publisher: Option<String> = row.get(2);
    let start_year: Option<i32> = row.get(3);
    let stored_publisher: Option<String> = row.get(4);
    let stored_volume: Option<String> = row.get(5);
    let (publisher_component, volume_component) = match (stored_publisher, stored_volume) {
        (Some(publisher), Some(volume)) if !volume.is_empty() => (publisher, volume),
        _ => (
            publisher_key(publisher.as_deref()),
            volume_run_key(&volume_name, start_year),
        ),
    };
    let Some(edition_key) =
        issue_edition_key_from_parts(&publisher_component, &volume_component, &issue_number)
    else {
        return Ok(None);
    };
    Ok(Some(IssueEdition {
        edition_key,
        series_edition_key: series_edition_key_from_parts(&publisher_component, &volume_component),
        publisher_key: publisher_component,
        volume_key: volume_component,
        issue_number_key: crate::comicvine_global_identity::issue_number_key(&issue_number),
    }))
}

/// Serialize writers for one canonical edition and one provider identity.
/// Keys are sorted so concurrent writers cannot form a lock cycle. The locks
/// are transaction-scoped and release with commit or rollback.
async fn lock_issue_mapping_scopes(
    tx: &Transaction<'_>,
    edition_key: &str,
    external_id: &str,
) -> Result<(), ApiError> {
    let mut keys = vec![
        edition_key.to_owned(),
        format!("identity:comicvine:issue:{external_id}"),
    ];
    keys.sort();
    keys.dedup();
    for key in keys {
        tx.query_one(
            "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
            &[&key],
        )
        .await
        .map_err(db::query_error)?;
    }
    Ok(())
}

async fn load_issue_mapping_by_id(
    tx: &Transaction<'_>,
    id: i32,
) -> Result<Option<ExistingIssueMapping>, ApiError> {
    Ok(tx
        .query_opt(
            &format!(
                "SELECT {EXISTING_ISSUE_COLUMNS} \
                 FROM global_comicvine_issue_mappings WHERE id = $1 FOR UPDATE"
            ),
            &[&id],
        )
        .await
        .map_err(db::query_error)?
        .as_ref()
        .map(existing_issue_mapping))
}

async fn load_issue_mapping_by_identity(
    tx: &Transaction<'_>,
    external_identity_id: i32,
) -> Result<Option<ExistingIssueMapping>, ApiError> {
    Ok(tx
        .query_opt(
            &format!(
                "SELECT {EXISTING_ISSUE_COLUMNS} \
                 FROM global_comicvine_issue_mappings \
                 WHERE external_identity_id = $1 FOR UPDATE"
            ),
            &[&external_identity_id],
        )
        .await
        .map_err(db::query_error)?
        .as_ref()
        .map(existing_issue_mapping))
}

async fn load_issue_mapping_by_edition(
    tx: &Transaction<'_>,
    edition_key: &str,
) -> Result<Option<ExistingIssueMapping>, ApiError> {
    Ok(tx
        .query_opt(
            &format!(
                "SELECT {EXISTING_ISSUE_COLUMNS} \
                 FROM global_comicvine_issue_mappings \
                 WHERE edition_key = $1 FOR UPDATE"
            ),
            &[&edition_key],
        )
        .await
        .map_err(db::query_error)?
        .as_ref()
        .map(existing_issue_mapping))
}

/// A confirmed row is trusted. Its evidence owner (the migrating user or the
/// reader who first confirmed it) and administrators may change it; another
/// ordinary reader may not.
fn may_write_mapping(row: &ExistingIssueMapping, user_id: i32, admin: bool) -> bool {
    row.status != "confirmed"
        || admin
        || row
            .evidence_user
            .as_deref()
            .and_then(|value| value.parse::<i32>().ok())
            == Some(user_id)
}

fn mapping_evidence(source: &str, user_id: i32, extra: Option<&Value>) -> Value {
    let mut evidence = serde_json::Map::new();
    evidence.insert("source".to_owned(), json!(source));
    evidence.insert("user_id".to_owned(), json!(user_id));
    if let Some(Value::Object(extra)) = extra {
        for (key, value) in extra {
            evidence.insert(key.clone(), value.clone());
        }
    }
    Value::Object(evidence)
}

async fn series_mapping_id(
    tx: &Transaction<'_>,
    edition: &IssueEdition,
) -> Result<Option<i32>, ApiError> {
    let Some(key) = edition.series_edition_key.as_deref() else {
        return Ok(None);
    };
    Ok(tx
        .query_opt(
            "SELECT id FROM global_comicvine_series_mappings \
             WHERE edition_key = $1 AND status = 'confirmed' LIMIT 1",
            &[&key],
        )
        .await
        .map_err(db::query_error)?
        .map(|row| row.get(0)))
}

async fn point_issue_at_mapping(
    tx: &Transaction<'_>,
    issue_id: i32,
    mapping_id: i32,
) -> Result<(), ApiError> {
    tx.execute(
        "UPDATE issues SET global_issue_mapping_id = $2 WHERE id = $1",
        &[&issue_id, &mapping_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// One canonical write payload: the identity, edition and provenance that a
/// manual confirm/correct persists on the shared mapping row.
struct MappingTarget<'a> {
    identity_key: &'a str,
    external_identity_id: i32,
    edition: &'a IssueEdition,
    series_mapping_id: Option<i32>,
    provenance_source: &'a str,
    evidence: &'a Value,
}

/// Update an existing edition row to a new canonical identity, preserving the
/// edition while replacing the provider identity and its provenance. The
/// caller has already proven the target edition has no competing row, so moving
/// the row to `edition.edition_key` cannot violate the edition unique key.
async fn replace_mapping_identity(
    tx: &Transaction<'_>,
    row_id: i32,
    target: &MappingTarget<'_>,
) -> Result<(), ApiError> {
    tx.execute(
        "UPDATE global_comicvine_issue_mappings \
         SET identity_key = $2, external_identity_id = $3, edition_key = $4, \
             series_mapping_id = $5, publisher_key = $6, volume_key = $7, \
             issue_number_key = $8, status = 'confirmed', provenance_source = $9, \
             confidence = 1.0, evidence_json = $10::jsonb, updated_at = now() \
         WHERE id = $1",
        &[
            &row_id,
            &target.identity_key,
            &target.external_identity_id,
            &target.edition.edition_key,
            &target.series_mapping_id,
            &target.edition.publisher_key,
            &target.edition.volume_key,
            &target.edition.issue_number_key,
            &target.provenance_source,
            &target.evidence,
        ],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Confirm or correct one issue's canonical global mapping. A correction
/// changes the global row (identity, provenance and evidence), never only the
/// reader's personal mapping. Writes are serialized per edition and identity,
/// and a trusted row owned by another reader is refused with
/// [`GlobalIssueWrite::Denied`] instead of being overwritten.
pub async fn upsert_global_issue_mapping(
    tx: &Transaction<'_>,
    user_id: i32,
    issue_id: i32,
    external_identity_id: i32,
    external_id: &str,
    provenance_source: &str,
    extra_evidence: Option<&Value>,
) -> Result<GlobalIssueWrite, ApiError> {
    let Some(edition) = issue_edition(tx, issue_id, external_identity_id).await? else {
        return Ok(GlobalIssueWrite::Skipped);
    };
    lock_issue_mapping_scopes(tx, &edition.edition_key, external_id).await?;
    let identity_key = comicvine_issue_identity_key(external_id);
    let evidence = mapping_evidence(provenance_source, user_id, extra_evidence);
    let series_id = series_mapping_id(tx, &edition).await?;
    let local_reference: Option<i32> = tx
        .query_one(
            "SELECT global_issue_mapping_id FROM issues WHERE id = $1 FOR UPDATE",
            &[&issue_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    let by_identity = load_issue_mapping_by_identity(tx, external_identity_id).await?;
    let by_reference = match local_reference {
        Some(id) => load_issue_mapping_by_id(tx, id).await?,
        None => None,
    };
    let by_edition = load_issue_mapping_by_edition(tx, &edition.edition_key).await?;
    // Prefer this issue's own edition row: a local reference can point at a
    // row another issue created for the same identity, and a correction must
    // target the edition's canonical row, not that different edition's row.
    let current = by_edition.or(by_reference);
    let admin = identity::is_admin(tx, user_id).await?;
    let target = MappingTarget {
        identity_key: &identity_key,
        external_identity_id,
        edition: &edition,
        series_mapping_id: series_id,
        provenance_source,
        evidence: &evidence,
    };

    if let Some(row) = current {
        if row.external_identity_id == external_identity_id {
            if row.status == "confirmed" {
                // Idempotent re-confirmation keeps the first authority and its
                // provenance instead of rewriting another reader's trust.
                tx.execute(
                    "UPDATE global_comicvine_issue_mappings \
                     SET provenance_source = COALESCE(provenance_source, $2), updated_at = now() \
                     WHERE id = $1",
                    &[&row.id, &provenance_source],
                )
                .await
                .map_err(db::query_error)?;
            } else {
                replace_mapping_identity(tx, row.id, &target).await?;
            }
            point_issue_at_mapping(tx, issue_id, row.id).await?;
            return Ok(GlobalIssueWrite::Applied);
        }
        if !may_write_mapping(&row, user_id, admin) {
            return Ok(GlobalIssueWrite::Denied(GlobalIssueConflict {
                edition_key: row.edition_key,
                winning_mapping_id: row.id,
                competing_identity_key: identity_key.clone(),
                competing_external_id: external_id.to_owned(),
            }));
        }
        if let Some(other) = by_identity.as_ref().filter(|other| other.id != row.id) {
            // The target identity is already canonical at another edition.
            // Retire this edition's stale row (only when the row really is this
            // edition's row) and point the reader at the identity's existing
            // canonical home instead of duplicating it.
            if row.edition_key == edition.edition_key {
                tx.execute(
                    "UPDATE global_comicvine_issue_mappings \
                     SET status = 'unresolved', provenance_source = $2, confidence = NULL, \
                         evidence_json = $3::jsonb, updated_at = now() \
                     WHERE id = $1",
                    &[&row.id, &provenance_source, &evidence],
                )
                .await
                .map_err(db::query_error)?;
            }
            point_issue_at_mapping(tx, issue_id, other.id).await?;
            return Ok(GlobalIssueWrite::Applied);
        }
        replace_mapping_identity(tx, row.id, &target).await?;
        point_issue_at_mapping(tx, issue_id, row.id).await?;
        return Ok(GlobalIssueWrite::Applied);
    }

    if let Some(other) = by_identity {
        if other.status == "confirmed" {
            tx.execute(
                "UPDATE global_comicvine_issue_mappings \
                 SET provenance_source = COALESCE(provenance_source, $2), updated_at = now() \
                 WHERE id = $1",
                &[&other.id, &provenance_source],
            )
            .await
            .map_err(db::query_error)?;
        } else {
            replace_mapping_identity(tx, other.id, &target).await?;
        }
        point_issue_at_mapping(tx, issue_id, other.id).await?;
        return Ok(GlobalIssueWrite::Applied);
    }

    let mapping_id: i32 = tx
        .query_one(
            "INSERT INTO global_comicvine_issue_mappings \
                (identity_key, external_identity_id, edition_key, series_mapping_id, \
                 publisher_key, volume_key, issue_number_key, status, provenance_source, \
                 confidence, evidence_json, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, 'confirmed', $8, 1.0, $9::jsonb, now(), now()) \
             RETURNING id",
            &[
                &identity_key,
                &external_identity_id,
                &edition.edition_key,
                &series_id,
                &edition.publisher_key,
                &edition.volume_key,
                &edition.issue_number_key,
                &provenance_source,
                &evidence,
            ],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    point_issue_at_mapping(tx, issue_id, mapping_id).await?;
    Ok(GlobalIssueWrite::Applied)
}

/// Remove/unlink one issue's canonical global mapping. The row becomes
/// `unresolved` with provenance so a later reader can re-confirm it; the
/// identity and its provider metadata stay intact. Another reader's trusted
/// confirmed row is never unlinked by an ordinary user: their personal
/// unlink still succeeds, but the shared mapping is left alone.
pub async fn unlink_global_issue_mapping(
    tx: &Transaction<'_>,
    user_id: i32,
    issue_id: i32,
    external_identity_id: i32,
    external_id: &str,
) -> Result<GlobalIssueWrite, ApiError> {
    let Some(edition) = issue_edition(tx, issue_id, external_identity_id).await? else {
        return Ok(GlobalIssueWrite::Skipped);
    };
    lock_issue_mapping_scopes(tx, &edition.edition_key, external_id).await?;
    let local_reference: Option<i32> = tx
        .query_one(
            "SELECT global_issue_mapping_id FROM issues WHERE id = $1 FOR UPDATE",
            &[&issue_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    let by_reference = match local_reference {
        Some(id) => load_issue_mapping_by_id(tx, id).await?,
        None => None,
    };
    let by_edition = load_issue_mapping_by_edition(tx, &edition.edition_key).await?;
    let Some(row) = by_edition.or(by_reference) else {
        return Ok(GlobalIssueWrite::Skipped);
    };
    let admin = identity::is_admin(tx, user_id).await?;
    // Only this issue's canonical edition row is unlinked. A cross-edition
    // reference (the same provider identity backing another edition) is left
    // alone so one reader's personal unlink never retires another edition's
    // canonical mapping.
    if row.edition_key == edition.edition_key && may_write_mapping(&row, user_id, admin) {
        let evidence = mapping_evidence("user_unlinked", user_id, None);
        tx.execute(
            "UPDATE global_comicvine_issue_mappings \
             SET status = 'unresolved', provenance_source = $2, confidence = NULL, \
                 evidence_json = $3::jsonb, updated_at = now() \
             WHERE id = $1",
            &[&row.id, &"user_unlinked", &evidence],
        )
        .await
        .map_err(db::query_error)?;
    }
    // The personal issue no longer claims a canonical identity, whether or not
    // the shared row was retired.
    tx.execute(
        "UPDATE issues SET global_issue_mapping_id = NULL WHERE id = $1",
        &[&issue_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(GlobalIssueWrite::Applied)
}
