//! Global ComicVine canonical identity keys (#6516, child of #6201).
//!
//! The V14 migration creates the global mapping layer
//! (`global_comicvine_series_mappings`, `global_comicvine_issue_mappings`,
//! `global_comicvine_mapping_conflicts`) independently of any user's
//! thread/issue rows. Each mapping is keyed by an edition-aware canonical
//! identity — publisher, volume/run and issue number, including annuals,
//! specials, suffixes and variants — and points at the existing global
//! `external_identities` row through the V12/V13 identity key scheme
//! (`identity:<provider>:<entity_type>:<external_id>`).
//!
//! The derivations here are pure functions so the migration backfill (a later
//! child), the write paths and the unit tests all share one definition. The
//! edition keys never merge comics by title or issue number alone: an issue
//! key always carries publisher + volume/run + canonical issue label, and an
//! unidentifiable (empty) volume or issue label yields no key at all instead of
//! collapsing distinct comics onto one edition.

use crate::comicvine_matching::{normalize_issue_label, normalize_title};
use crate::{auth::identity, db, ApiError};
use serde_json::{json, Value};
use tokio_postgres::Transaction;

/// Provider namespace shared with `external_identities.provider`.
pub const COMICVINE_PROVIDER: &str = "comicvine";
/// Entity type for ComicVine volumes, shared with `external_identities.entity_type`.
pub const SERIES_ENTITY_TYPE: &str = "series";
/// Entity type for ComicVine issues, shared with `external_identities.entity_type`.
pub const ISSUE_ENTITY_TYPE: &str = "issue";

/// Key prefix of a series edition key.
pub const SERIES_EDITION_PREFIX: &str = "series-edition:";
/// Key prefix of an issue edition key.
pub const ISSUE_EDITION_PREFIX: &str = "issue-edition:";

/// Mapping statuses shared with the `status` CHECK constraints of the V14
/// mapping tables (and with the per-user mapping tables).
pub const MAPPING_STATUSES: [&str; 5] = [
    "unresolved",
    "candidate",
    "confirmed",
    "rejected",
    "deferred",
];

/// Canonical comic identity key in the V12/V13 scheme:
/// `identity:<provider>:<entity_type>:<external_id>`.
pub fn identity_key(provider: &str, entity_type: &str, external_id: &str) -> String {
    format!("identity:{provider}:{entity_type}:{external_id}")
}

/// Identity key of the `external_identities` row for a ComicVine volume.
pub fn comicvine_series_identity_key(external_id: &str) -> String {
    identity_key(COMICVINE_PROVIDER, SERIES_ENTITY_TYPE, external_id)
}

/// Identity key of the `external_identities` row for a ComicVine issue.
pub fn comicvine_issue_identity_key(external_id: &str) -> String {
    identity_key(COMICVINE_PROVIDER, ISSUE_ENTITY_TYPE, external_id)
}

/// Publisher component of an edition key: the canonical title slug, or an
/// empty component when the publisher is unknown. An empty publisher never
/// merges two comics by itself; the volume/run and issue number components
/// still have to agree.
pub fn publisher_key(publisher: Option<&str>) -> String {
    publisher.map_or_else(String::new, normalize_title)
}

/// Split a trailing ` (YYYY)` run year off a volume name, returning the
/// collapsed base name and the embedded year, if any.
fn split_trailing_year(value: &str) -> (String, Option<i32>) {
    let collapsed = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some(inner) = collapsed.strip_suffix(')') {
        if let Some(open) = inner.rfind('(') {
            let year = &inner[open + 1..];
            if year.len() == 4
                && year.bytes().all(|b| b.is_ascii_digit())
                && inner[..open].ends_with(' ')
            {
                return (
                    inner[..open].trim_end().to_string(),
                    year.parse::<i32>().ok(),
                );
            }
        }
    }
    (collapsed, None)
}

/// Volume/run component of an edition key: the normalized volume name plus
/// the run year, taken from `start_year` when known and otherwise from a
/// trailing ` (YYYY)` in the name. Distinct runs of the same title (different
/// years) and distinct volumes stay distinct. Returns an empty component when
/// the volume name carries no identity.
pub fn volume_run_key(volume_name: &str, start_year: Option<i32>) -> String {
    let (base, embedded_year) = split_trailing_year(volume_name);
    let base = normalize_title(&base);
    if base.is_empty() {
        return String::new();
    }
    match start_year.or(embedded_year) {
        Some(year) => format!("{base}::y{year}"),
        None => base,
    }
}

/// Canonical issue-label component of an edition key. Reuses the shared
/// ComicVine label normalizer, so `Annual 1`, `Special`, `1.MU` and `1/2` are
/// four distinct identities and never collapse into the plain `1`; `½` and
/// `1/2` share one identity. An empty label yields an empty component, which
/// makes the issue edition key unidentifiable rather than mergeable.
pub fn issue_number_key(issue_number: &str) -> String {
    normalize_issue_label(issue_number).canonical
}

/// Edition-aware canonical series identity: publisher + volume/run. Returns
/// `None` when the volume name carries no identity, because a series is never
/// keyed by publisher or title fragments alone.
pub fn series_edition_key(
    publisher: Option<&str>,
    volume_name: &str,
    start_year: Option<i32>,
) -> Option<String> {
    let volume = volume_run_key(volume_name, start_year);
    if volume.is_empty() {
        return None;
    }
    Some(format!(
        "{SERIES_EDITION_PREFIX}{}:{}",
        publisher_key(publisher),
        volume
    ))
}

/// Edition-aware canonical issue identity: publisher + volume/run + issue
/// number. Returns `None` when the volume or the issue label carries no
/// identity, so comics are never merged by title or number alone.
pub fn issue_edition_key(
    publisher: Option<&str>,
    volume_name: &str,
    start_year: Option<i32>,
    issue_number: &str,
) -> Option<String> {
    let volume = volume_run_key(volume_name, start_year);
    let number = issue_number_key(issue_number);
    if volume.is_empty() || number.is_empty() {
        return None;
    }
    Some(format!(
        "{ISSUE_EDITION_PREFIX}{}:{}:{}",
        publisher_key(publisher),
        volume,
        number
    ))
}

/// Outcome of a manual write against the global issue mapping table.
pub enum GlobalIssueWrite {
    /// The canonical row was written and the local issue now references it.
    Applied(i32),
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

/// Derive the canonical edition of a local issue from its own title/number and
/// the provider identity's stored publisher/start year. This mirrors the
/// V15/V16 backfill exactly, so a manual write updates the row the migration
/// already created instead of starting a parallel mapping.
async fn issue_edition(
    tx: &Transaction<'_>,
    issue_id: i32,
    external_identity_id: i32,
) -> Result<Option<IssueEdition>, ApiError> {
    let row = tx
        .query_one(
            "SELECT i.issue_number, t.title, \
                    ei.metadata_json ->> 'publisher', \
                    NULLIF(ei.metadata_json ->> 'start_year', '')::int \
             FROM issues i \
             JOIN threads t ON t.id = i.thread_id \
             JOIN external_identities ei ON ei.id = $2 \
             WHERE i.id = $1",
            &[&issue_id, &external_identity_id],
        )
        .await
        .map_err(db::query_error)?;
    let issue_number: String = row.get(0);
    let volume_name: String = row.get(1);
    let publisher: Option<String> = row.get(2);
    let start_year: Option<i32> = row.get(3);
    let Some(edition_key) = issue_edition_key(
        publisher.as_deref(),
        &volume_name,
        start_year,
        &issue_number,
    ) else {
        return Ok(None);
    };
    Ok(Some(IssueEdition {
        edition_key,
        series_edition_key: series_edition_key(publisher.as_deref(), &volume_name, start_year),
        publisher_key: publisher_key(publisher.as_deref()),
        volume_key: volume_run_key(&volume_name, start_year),
        issue_number_key: issue_number_key(&issue_number),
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

fn mapping_evidence(source: &str, user_id: i32, extra: Option<&Value>) -> String {
    let mut evidence = serde_json::Map::new();
    evidence.insert("source".to_owned(), json!(source));
    evidence.insert("user_id".to_owned(), json!(user_id));
    if let Some(Value::Object(extra)) = extra {
        for (key, value) in extra {
            evidence.insert(key.clone(), value.clone());
        }
    }
    Value::Object(evidence).to_string()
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

/// Update an existing edition row to a new canonical identity, preserving the
/// edition while replacing the provider identity and its provenance.
async fn replace_mapping_identity(
    tx: &Transaction<'_>,
    row_id: i32,
    identity_key: &str,
    external_identity_id: i32,
    edition: &IssueEdition,
    series_mapping_id: Option<i32>,
    provenance_source: &str,
    evidence: &str,
) -> Result<(), ApiError> {
    tx.execute(
        "UPDATE global_comicvine_issue_mappings \
         SET identity_key = $2, external_identity_id = $3, series_mapping_id = $4, \
             publisher_key = $5, volume_key = $6, issue_number_key = $7, \
             status = 'confirmed', provenance_source = $8, confidence = 1.0, \
             evidence_json = $9::jsonb, updated_at = now() \
         WHERE id = $1",
        &[
            &row_id,
            &identity_key,
            &external_identity_id,
            &series_mapping_id,
            &edition.publisher_key,
            &edition.volume_key,
            &edition.issue_number_key,
            &provenance_source,
            &evidence,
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
    let current = match local_reference {
        Some(id) => load_issue_mapping_by_id(tx, id).await?,
        None => load_issue_mapping_by_edition(tx, &edition.edition_key).await?,
    };
    let admin = identity::is_admin(tx, user_id).await?;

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
                replace_mapping_identity(
                    tx,
                    row.id,
                    &identity_key,
                    external_identity_id,
                    &edition,
                    series_id,
                    provenance_source,
                    &evidence,
                )
                .await?;
            }
            point_issue_at_mapping(tx, issue_id, row.id).await?;
            return Ok(GlobalIssueWrite::Applied(row.id));
        }
        if !may_write_mapping(&row, user_id, admin) {
            return Ok(GlobalIssueWrite::Denied(GlobalIssueConflict {
                edition_key: row.edition_key,
                winning_mapping_id: row.id,
                competing_identity_key: identity_key,
                competing_external_id: external_id.to_owned(),
            }));
        }
        if let Some(other) = by_identity.as_ref().filter(|other| other.id != row.id) {
            // The target identity is already canonical at another edition.
            // Retire this edition's stale row and point the reader at the
            // identity's existing canonical home instead of duplicating it.
            tx.execute(
                "UPDATE global_comicvine_issue_mappings \
                 SET status = 'unresolved', provenance_source = $2, confidence = NULL, \
                     evidence_json = $3::jsonb, updated_at = now() \
                 WHERE id = $1",
                &[&row.id, &provenance_source, &evidence],
            )
            .await
            .map_err(db::query_error)?;
            point_issue_at_mapping(tx, issue_id, other.id).await?;
            return Ok(GlobalIssueWrite::Applied(other.id));
        }
        replace_mapping_identity(
            tx,
            row.id,
            &identity_key,
            external_identity_id,
            &edition,
            series_id,
            provenance_source,
            &evidence,
        )
        .await?;
        point_issue_at_mapping(tx, issue_id, row.id).await?;
        return Ok(GlobalIssueWrite::Applied(row.id));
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
            replace_mapping_identity(
                tx,
                other.id,
                &identity_key,
                external_identity_id,
                &edition,
                series_id,
                provenance_source,
                &evidence,
            )
            .await?;
        }
        point_issue_at_mapping(tx, issue_id, other.id).await?;
        return Ok(GlobalIssueWrite::Applied(other.id));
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
    Ok(GlobalIssueWrite::Applied(mapping_id))
}

/// Remove/unlink one issue's canonical global mapping. The row becomes
/// `unresolved` with provenance so a later reader can re-confirm it; the
/// identity and its provider metadata stay intact. Another reader's trusted
/// confirmed row is never unlinked by an ordinary user.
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
    let current = match local_reference {
        Some(id) => load_issue_mapping_by_id(tx, id).await?,
        None => load_issue_mapping_by_edition(tx, &edition.edition_key).await?,
    };
    let Some(row) = current else {
        return Ok(GlobalIssueWrite::Skipped);
    };
    let admin = identity::is_admin(tx, user_id).await?;
    if !may_write_mapping(&row, user_id, admin) {
        return Ok(GlobalIssueWrite::Denied(GlobalIssueConflict {
            edition_key: row.edition_key,
            winning_mapping_id: row.id,
            competing_identity_key: comicvine_issue_identity_key(external_id),
            competing_external_id: external_id.to_owned(),
        }));
    }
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
    Ok(GlobalIssueWrite::Applied(row.id))
}

/// Retain a refused overwrite as durable conflict evidence. Called after the
/// refused transaction has rolled back, so the losing reader's personal rows
/// never become a silent override.
pub async fn record_global_issue_conflict(
    tx: &Transaction<'_>,
    user_id: i32,
    conflict: &GlobalIssueConflict,
) -> Result<(), ApiError> {
    let numeric_id: i32 = conflict
        .competing_external_id
        .parse()
        .map_err(|_| ApiError::Internal("competing ComicVine id is not numeric".to_owned()))?;
    let external_url = format!("https://comicvine.gamespot.com/issue/4000-{numeric_id}/");
    let identity_id: i32 = tx
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, \
                 created_at, updated_at) \
             VALUES ('comicvine', 'issue', $1, $2, '{}'::json, now(), now()) \
             ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity \
             DO UPDATE SET external_url = EXCLUDED.external_url \
             RETURNING id",
            &[&conflict.competing_external_id, &external_url],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    let evidence = json!({
        "source": "competing_confirmation",
        "user_id": user_id,
        "external_id": conflict.competing_external_id,
    })
    .to_string();
    tx.execute(
        "INSERT INTO global_comicvine_mapping_conflicts \
            (mapping_kind, edition_key, winning_issue_mapping_id, \
             competing_identity_key, competing_external_identity_id, reason, \
             evidence_json, resolved_at, created_at) \
         VALUES ('issue', $1, $2, $3, $4, 'conflicting_confirmation', $5::jsonb, NULL, now()) \
         ON CONFLICT (mapping_kind, edition_key, competing_identity_key) DO NOTHING",
        &[
            &conflict.edition_key,
            &conflict.winning_mapping_id,
            &conflict.competing_identity_key,
            &identity_id,
            &evidence,
        ],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}
