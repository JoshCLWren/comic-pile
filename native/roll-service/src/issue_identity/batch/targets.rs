use super::write::failure;
use super::{j_opt_i32, j_str, CommitErr, JsonValue};
use crate::issue_identity::DbExec;
use std::collections::{HashMap, HashSet};
type Entry = serde_json::Map<String, JsonValue>;

#[derive(Clone, Hash, PartialEq, Eq)]
enum Key {
    Mapped(i32),
    Title(String),
}

fn title(e: &Entry, run: usize) -> String {
    let mut suffix = j_opt_i32(e, "volume_year")
        .map(|y| format!(" ({y})"))
        .unwrap_or_default();
    if run > 1 {
        suffix.push_str(&format!(" (run {run})"));
    }
    let base: String = format!("CBL: {}", j_str(e, "series_name"))
        .chars()
        .take(200usize.saturating_sub(suffix.len()))
        .collect();
    format!("{}{suffix}", base.trim_end())
}

pub(super) async fn resolve(
    tx: &impl DbExec,
    user: i32,
    entries: &[&Entry],
) -> Result<Vec<i32>, CommitErr> {
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    let mut existing = HashMap::new();
    let mut used = HashSet::new();
    let mut max_rank = 0i32;
    for row in tx
        .run_query(
            "SELECT t.id,t.title,t.queue_position,m.external_identity_id
        FROM threads t LEFT JOIN thread_external_series_mappings m ON m.thread_id=t.id
        WHERE t.user_id=$1 ORDER BY t.id FOR UPDATE OF t",
            &[&user],
        )
        .await
        .map_err(failure)?
    {
        let id: i32 = row.get(0);
        let name: String = row.get(1);
        max_rank = max_rank.max(row.get(2));
        used.insert(name.clone());
        existing.insert(Key::Title(name), id);
        if let Some(ext) = row.get::<_, Option<i32>>(3) {
            existing.entry(Key::Mapped(ext)).or_insert(id);
        }
    }
    let mut pending = HashMap::new();
    let mut titles = Vec::new();
    let mut identities = Vec::new();
    let mut keys = Vec::new();
    let mut issue_keys = HashMap::new();
    for &entry in entries {
        let ext = j_opt_i32(entry, "external_series_identity_id");
        let key = ext
            .map(Key::Mapped)
            .unwrap_or_else(|| Key::Title(title(entry, 1)));
        // Repeated source occurrences share the first target for this identity.
        if let Some(issue) = j_opt_i32(entry, "external_issue_identity_id") {
            if let Some(previous) = issue_keys.insert(issue, key.clone()) {
                issue_keys.insert(issue, previous.clone());
                keys.push(previous);
                continue;
            }
        }
        if !existing.contains_key(&key) && !pending.contains_key(&key) {
            let mut run = 1;
            let mut name = title(entry, run);
            while !used.insert(name.clone()) {
                run += 1;
                name = title(entry, run);
            }
            pending.insert(key.clone(), name.clone());
            identities.push(ext);
            titles.push(name);
        }
        keys.push(key);
    }
    if !titles.is_empty() {
        let rows = tx.run_query(
            "WITH input AS (
            SELECT * FROM unnest($1::text[],$2::int[]) WITH ORDINALITY AS u(name,ext,n)
        ), added AS (
            INSERT INTO threads(user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
            SELECT $3,name,0,$4::int+n,'active',0,'not_started',NOW() FROM input ORDER BY n
            RETURNING id,title
        ), mappings AS (
            INSERT INTO thread_external_series_mappings(thread_id,external_identity_id,status,evidence_source,created_at,updated_at)
            SELECT id,ext,'confirmed','cbl_adoption_commit',NOW(),NOW() FROM added JOIN input ON title=name WHERE ext IS NOT NULL
        ) SELECT id,title FROM added",
            &[&titles, &identities, &user, &max_rank],
        ).await.map_err(failure)?;
        let by_name: HashMap<String, i32> = rows.iter().map(|r| (r.get(1), r.get(0))).collect();
        for (key, name) in pending {
            let id = by_name
                .get(&name)
                .ok_or_else(|| CommitErr::Unexpected("missing inserted thread".into()))?;
            existing.insert(key, *id);
        }
    }
    Ok(keys.iter().map(|key| existing[key]).collect())
}
