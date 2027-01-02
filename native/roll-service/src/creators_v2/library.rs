//! The user-scoped library snapshot and the candidate-thread read.

use super::*;

// ---------------------------------------------------------------------------
// Shared, user-scoped library snapshot
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(super) struct OwnedIssue {
    pub(super) id: i64,
    pub(super) status: String,
    pub(super) thread_id: i64,
    pub(super) thread_title: String,
    pub(super) issue_number: String,
    pub(super) queue_position: i64,
    pub(super) position: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CreatorCredit {
    pub(super) external_id: i64,
    pub(super) roles: Vec<String>,
    pub(super) display_name: String,
}

#[derive(Debug, Clone)]
pub(super) struct CreatorLibrary {
    pub(super) issues: Vec<OwnedIssue>,
    pub(super) issue_index: HashMap<i64, usize>,
    pub(super) credits: HashMap<i64, Vec<CreatorCredit>>,
    pub(super) ratings: HashMap<i64, f64>,
    pub(super) rating_timestamps: HashMap<i64, DateTime<Utc>>,
    pub(super) metadata_issues: HashSet<i64>,
    /// Read-without-rating audit cause keys for issues that are read and have
    /// no effective rating, matching Python's `classify_issue_ids` contract.
    pub(super) missing_rating_causes: HashMap<i64, String>,
    /// Set-based library-wide coverage totals for scoped loads.
    pub(super) coverage_override: Option<CreatorSummaryCoverage>,
}

impl CreatorLibrary {
    pub(super) fn issue(&self, id: i64) -> Option<&OwnedIssue> {
        self.issue_index.get(&id).map(|i| &self.issues[*i])
    }
}

pub(super) fn manual_creator_id(name: &str) -> i64 {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(name.as_bytes());
    // GenericArray does not implement LowerHex; render each byte explicitly so
    // the 64 hex chars match Python's int(hexdigest, 16) modulo arithmetic.
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let mut acc: i64 = 0;
    for ch in hex.chars() {
        if let Some(digit) = ch.to_digit(16) {
            acc = (acc * 16 + digit as i64) % MANUAL_CREATOR_ID_BASE;
        }
    }
    MANUAL_CREATOR_ID_BASE + acc
}

pub(super) fn normalize_manual_role(role: &str) -> Option<String> {
    let normalized = role
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if normalized.is_empty() {
        return None;
    }
    Some(match normalized.as_str() {
        "cover artist" => "cover".to_string(),
        "penciller" => "penciler".to_string(),
        _ => normalized,
    })
}

/// The reader's manual credit rows, in position order per thread.
pub(super) const MANUAL_CREDIT_ROWS: &str = "SELECT mc.thread_id::bigint, mc.name, mc.role
             FROM public.thread_manual_credits mc
             JOIN public.threads t ON t.id = mc.thread_id
             WHERE t.user_id = $1
                   AND ($2::bigint[] IS NULL OR mc.thread_id = ANY($2::bigint[]))
             ORDER BY mc.thread_id, mc.\"position\"";

/// Collapse Unicode whitespace and trim, matching Rust's `split_whitespace`
/// normalization that both manual names and roles use.
pub(super) fn normalized_sql_field(field: &str) -> String {
    let whitespace = [
        9, 10, 11, 12, 13, 32, 133, 160, 5760, 8192, 8193, 8194, 8195, 8196, 8197, 8198, 8199,
        8200, 8201, 8202, 8232, 8233, 8239, 8287, 12288,
    ]
    .iter()
    .map(|code| format!("chr({code})"))
    .collect::<Vec<_>>()
    .join(" || ");
    format!(
        "btrim(regexp_replace(translate({field}, {whitespace}, repeat(' ', 25)), ' +', ' ', 'g'))"
    )
}

/// SQL form of `manual_creator_id` over a SHA-256 `digest` of a normalized
/// name: the big-endian integer mod 1e9, offset by the manual id base.
pub(super) fn manual_creator_id_sql(digest: &str) -> String {
    format!(
        "(1000000000 + (
             SELECT mod(sum(get_byte({digest}, gs.i)::numeric
                           * power(256::numeric, 31 - gs.i)), 1000000000)
             FROM generate_series(0, 31) AS gs(i)))::bigint"
    )
}

/// Manual-credit threads whose normalized name hashes to one of the requested
/// creator ids. The hash matches `manual_creator_id` exactly: SHA-256 over
/// UTF-8 bytes, big-endian integer mod 1e9. Only matching thread ids cross the
/// wire, so unrelated manual credits do not grow the read.
pub(super) fn manual_candidate_threads_sql() -> String {
    let name = normalized_sql_field("mc.name");
    let creator_id = manual_creator_id_sql("digests.digest");
    format!(
        "WITH names AS (
             SELECT DISTINCT t.id::bigint AS thread_id, {name} AS name
             FROM public.thread_manual_credits mc
             JOIN public.threads t ON t.id = mc.thread_id
             WHERE t.user_id = $1),
         digests AS MATERIALIZED (
             SELECT names.thread_id,
                    sha256(convert_to(names.name, 'UTF8')) AS digest
             FROM names
             WHERE names.name <> ''),
         hashed AS (
             SELECT digests.thread_id, {creator_id} AS creator_id
             FROM digests)
         SELECT DISTINCT thread_id
         FROM hashed
         WHERE creator_id = ANY($2::bigint[])"
    )
}

/// Owned threads with a confirmed identity crediting a wanted ComicVine person.
pub(super) fn candidate_identity_threads_sql() -> String {
    format!(
        "WITH reader_identities AS MATERIALIZED (
             SELECT DISTINCT i.thread_id::bigint AS thread_id, m.external_identity_id
             FROM issues i
             JOIN threads t ON t.id = i.thread_id
             JOIN issue_external_identity_mappings m ON m.issue_id = i.id
             WHERE t.user_id = $1 AND m.status = 'confirmed'
                   AND i.merged_into_issue_id IS NULL)
         SELECT DISTINCT r.thread_id
         FROM reader_identities r
         {CV_PERSON_CREDITS}
         WHERE ce.comicvine_id = ANY($2::bigint[])"
    )
}

/// Load the reader-owned `thread_manual_credits` rows, per thread, in
/// `position` order. Soft-deleted threads never reach this read; ownership is
/// enforced through `threads.user_id`.
pub(super) async fn load_manual_credit_rows<C>(
    connection: &C,
    user_id: i32,
    thread_ids: Option<&[i64]>,
) -> Result<HashMap<i64, Vec<(String, Option<String>)>>, ApiError>
where
    C: tokio_postgres::GenericClient + Sync,
{
    let rows = connection
        .query(
            MANUAL_CREDIT_ROWS,
            &[&user_id, &thread_ids.map(<[i64]>::to_vec)],
        )
        .await
        .map_err(query_error)?;
    for row in &rows {
        crate::db::snapshot_cost::charge_row(row);
    }
    let mut by_thread: HashMap<i64, Vec<(String, Option<String>)>> = HashMap::new();
    for row in rows {
        by_thread
            .entry(row.get(0))
            .or_default()
            .push((row.get(1), row.get(2)));
    }
    Ok(by_thread)
}

/// Rebuild creator credits from one thread's position-ordered rows. Consecutive
/// rows with the same name form one credit (its roles in position order); a
/// `NULL` role is a credit with no role.
pub(super) fn extract_manual_credits(rows: &[(String, Option<String>)]) -> Vec<CreatorCredit> {
    let mut out: Vec<CreatorCredit> = Vec::new();
    let mut seen: HashSet<(i64, Vec<String>)> = HashSet::new();
    let mut index = 0;
    while index < rows.len() {
        let raw_name = rows[index].0.as_str();
        let mut roles_raw: Vec<String> = Vec::new();
        while index < rows.len() && rows[index].0 == raw_name {
            if let Some(role) = &rows[index].1 {
                roles_raw.push(role.clone());
            }
            index += 1;
        }
        let name = raw_name.trim();
        if name.is_empty() {
            continue;
        }
        let normalized_name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut roles: BTreeSet<String> = BTreeSet::new();
        for role in roles_raw {
            if let Some(normalized) = normalize_manual_role(&role) {
                roles.insert(normalized);
            }
        }
        let roles: Vec<String> = roles.into_iter().collect();
        let external_id = manual_creator_id(&normalized_name);
        if seen.insert((external_id, roles.clone())) {
            out.push(CreatorCredit {
                external_id,
                roles,
                display_name: normalized_name,
            });
        }
    }
    out.sort_by(|a, b| {
        a.external_id
            .cmp(&b.external_id)
            .then(a.roles.cmp(&b.roles))
    });
    out
}

/// Which part of a reader's library a request needs.
#[derive(Debug, Clone)]
pub(super) enum LibraryScope {
    /// Every owned issue (list, discoveries, team chemistry aggregate all creators).
    Full,
    /// Only series that can carry credits for the requested creator ids.
    Creators(Vec<i64>),
}

/// Thread ids that may carry credits for `creator_ids`: threads with a
/// confirmed ComicVine credit for one of them (filtered in SQL) plus threads
/// whose manual credits resolve to one of them.
pub(super) async fn candidate_threads<C>(
    connection: &C,
    user_id: i32,
    creator_ids: &[i64],
) -> Result<Vec<i64>, ApiError>
where
    C: tokio_postgres::GenericClient + Sync,
{
    let wanted: Vec<i64> = creator_ids.to_vec();
    let sql = candidate_identity_threads_sql();
    let rows = connection
        .query(sql.as_str(), &[&user_id, &wanted])
        .await
        .map_err(query_error)?;
    for row in &rows {
        crate::db::snapshot_cost::charge_row(row);
    }
    let manual_sql = manual_candidate_threads_sql();
    let manual_rows = connection
        .query(manual_sql.as_str(), &[&user_id, &wanted])
        .await
        .map_err(query_error)?;
    for row in &manual_rows {
        crate::db::snapshot_cost::charge_row(row);
    }
    let threads: BTreeSet<i64> = rows
        .iter()
        .chain(manual_rows.iter())
        .map(|row| row.get::<_, i64>(0))
        .collect();
    Ok(threads.into_iter().collect())
}
