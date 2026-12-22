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

pub(super) fn extract_manual_credits(raw: Option<&str>) -> Vec<CreatorCredit> {
    let Some(text) = raw else {
        return vec![];
    };
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(text) else {
        return vec![];
    };
    let mut out: Vec<CreatorCredit> = Vec::new();
    let mut seen: HashSet<(i64, Vec<String>)> = HashSet::new();
    for item in items {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(name) = obj
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|n| !n.is_empty())
        else {
            continue;
        };
        let normalized_name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let roles_raw: Vec<String> = match obj.get("roles") {
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
            Some(Value::String(s)) => s.split(',').map(str::to_string).collect(),
            _ => vec![],
        };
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

/// SQL predicate (over a jsonb element `c`) mirroring `extract_credits`
/// validity: an object with a string name that is non-blank after trimming and
/// an id that coerces to an integer (JSON integer or all-digit string).
pub(super) const CV_CREDIT_VALID: &str = r#"jsonb_typeof(c) = 'object'
    AND jsonb_typeof(c->'name') = 'string'
    AND btrim(c->>'name', E' \t\r\n') <> ''
    AND ((jsonb_typeof(c->'id') = 'number' AND c->>'id' ~ '^-?[0-9]{1,18}$')
         OR (jsonb_typeof(c->'id') = 'string' AND c->>'id' ~ '^[0-9]{1,18}$'))"#;

/// SQL predicate mirroring `extract_manual_credits` validity (object with a
/// non-blank string name).
pub(super) const MANUAL_CREDIT_VALID: &str = r#"jsonb_typeof(c) = 'object'
    AND jsonb_typeof(c->'name') = 'string'
    AND btrim(c->>'name', E' \t\r\n') <> ''"#;

/// Thread ids that may carry credits for `creator_ids`: threads with a
/// confirmed ComicVine credit for one of them (filtered in SQL) plus threads
/// whose manual credits resolve to one of them.
pub(super) async fn candidate_threads(
    connection: &deadpool_postgres::Object,
    user_id: i32,
    creator_ids: &[i64],
) -> Result<Vec<i64>, ApiError> {
    let wanted: Vec<String> = creator_ids.iter().map(|id| id.to_string()).collect();
    let sql = format!(
        "WITH reader_identities AS MATERIALIZED (
             SELECT DISTINCT i.thread_id::bigint AS thread_id, m.external_identity_id
             FROM issues i
             JOIN threads t ON t.id = i.thread_id
             JOIN issue_external_identity_mappings m ON m.issue_id = i.id
             WHERE t.user_id = $1 AND m.status = 'confirmed'
                   AND i.merged_into_issue_id IS NULL)
         SELECT DISTINCT r.thread_id
         FROM reader_identities r
         {CV_METADATA_FOR_IDENTITY}
         WHERE EXISTS (
             SELECT 1 FROM jsonb_array_elements({CV_CREDIT_ARRAYS}) c
             WHERE {CV_CREDIT_VALID}
                   AND COALESCE(NULLIF(ltrim(c->>'id', '0'), ''), '0') = ANY($2::text[]))"
    );
    let mut threads: BTreeSet<i64> = connection
        .query(sql.as_str(), &[&user_id, &wanted])
        .await
        .map_err(query_error)?
        .iter()
        .map(|row| row.get::<_, i64>(0))
        .collect();
    let wanted_set: HashSet<i64> = creator_ids.iter().copied().collect();
    for row in connection
        .query(
            "SELECT id::bigint, manual_creator_credits::text FROM threads
             WHERE user_id = $1 AND jsonb_typeof(manual_creator_credits::jsonb) = 'array'
                   AND jsonb_array_length(manual_creator_credits::jsonb) > 0",
            &[&user_id],
        )
        .await
        .map_err(query_error)?
    {
        let text: Option<String> = row.try_get(1).map_err(query_error)?;
        if extract_manual_credits(text.as_deref())
            .iter()
            .any(|credit| wanted_set.contains(&credit.external_id))
        {
            threads.insert(row.get(0));
        }
    }
    Ok(threads.into_iter().collect())
}
