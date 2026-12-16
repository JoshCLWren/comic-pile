use super::write::failure;
use super::{j_opt_i32, j_str, CommitErr, JsonValue};
use crate::issue_identity::{CollectionGuardState, DbExec};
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

pub(super) struct Pending {
    id: i32,
    title: String,
    identity: Option<i32>,
    volume: Option<(String, String)>,
}

pub(super) fn add_guard_volumes(guard: &mut CollectionGuardState, pending: &[Pending]) {
    for target in pending {
        if let Some(volume) = &target.volume {
            guard
                .thread_identities
                .entry(target.id)
                .or_default()
                .insert(volume.clone());
        }
    }
}

pub(super) async fn insert_admitted(
    tx: &impl DbExec,
    user: i32,
    pending: Vec<Pending>,
    admitted: &[i32],
) -> Result<(), CommitErr> {
    if pending.is_empty() {
        return Ok(());
    }
    let admitted: HashSet<_> = admitted.iter().copied().collect();
    let (mut ids, mut titles, mut identities) = (Vec::new(), Vec::new(), Vec::new());
    for target in pending {
        if admitted.contains(&target.id) {
            ids.push(target.id);
            titles.push(target.title);
            identities.push(target.identity);
        }
    }
    if !ids.is_empty() {
        tx.run_execute(
            "WITH input AS (
               SELECT * FROM unnest($1::int[], $2::text[], $3::int[]) AS u(id,name,ext)
             ), added AS (
               INSERT INTO threads(id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
               SELECT id,$4,name,0,0,'active',0,'not_started',NOW() FROM input
               RETURNING id
             )
             INSERT INTO thread_external_series_mappings(thread_id,external_identity_id,status,evidence_source,created_at,updated_at)
             SELECT id,ext,'confirmed','cbl_adoption_commit',NOW(),NOW()
             FROM added JOIN input USING (id) WHERE ext IS NOT NULL",
            &[&ids, &titles, &identities, &user],
        ).await.map_err(failure)?;
    }
    Ok(())
}

pub(super) async fn resolve(
    tx: &impl DbExec,
    user: i32,
    entries: &[&Entry],
) -> Result<(Vec<i32>, Vec<Pending>), CommitErr> {
    if entries.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    // Resolve every entry's target key first (#7109), so the thread load can
    // be scoped to candidates instead of locking and transferring the
    // reader's whole library. Repeated source occurrences share the first
    // target for this identity.
    let mut keys = Vec::with_capacity(entries.len());
    let mut issue_keys = HashMap::new();
    let mut distinct: Vec<(Key, &Entry)> = Vec::new();
    let mut seen_keys = HashSet::new();
    for &entry in entries {
        let ext = j_opt_i32(entry, "external_series_identity_id");
        let key = ext
            .map(Key::Mapped)
            .unwrap_or_else(|| Key::Title(title(entry, 1)));
        if let Some(issue) = j_opt_i32(entry, "external_issue_identity_id") {
            if let Some(previous) = issue_keys.insert(issue, key.clone()) {
                issue_keys.insert(issue, previous.clone());
                keys.push(previous);
                continue;
            }
        }
        if seen_keys.insert(key.clone()) {
            distinct.push((key.clone(), entry));
        }
        keys.push(key);
    }
    // Only threads that can actually be targets are loaded and locked: ones
    // mapped to a candidate series identity, plus every `CBL: `-titled thread
    // (the only titles a generated adoption thread can collide with, because
    // `title(entry, run)` always starts with `CBL: ` and the run-suffix search
    // only ever probes such names). Threads outside both sets can never be
    // looked up by key or block a generated name, so outcomes are unchanged
    // while lock footprint and transfer size stop growing with the library.
    let mapped_ids: Vec<i32> = distinct
        .iter()
        .filter_map(|(key, _)| match key {
            Key::Mapped(ext) => Some(*ext),
            Key::Title(_) => None,
        })
        .collect();
    let mut existing = HashMap::new();
    let mut used = HashSet::new();
    for row in tx
        .run_query(
            "SELECT t.id,t.title,m.external_identity_id
        FROM threads t LEFT JOIN thread_external_series_mappings m
          ON m.thread_id=t.id AND m.external_identity_id = ANY($2)
        WHERE t.user_id=$1 AND (
          t.title LIKE 'CBL: %'
          OR EXISTS (SELECT 1 FROM thread_external_series_mappings mm
                     WHERE mm.thread_id=t.id AND mm.external_identity_id = ANY($2))
        ) ORDER BY t.id FOR UPDATE OF t",
            &[&user, &mapped_ids],
        )
        .await
        .map_err(failure)?
    {
        let id: i32 = row.get(0);
        let name: String = row.get(1);
        used.insert(name.clone());
        existing.insert(Key::Title(name), id);
        if let Some(ext) = row.get::<_, Option<i32>>(2) {
            existing.entry(Key::Mapped(ext)).or_insert(id);
        }
    }
    let mut pending = HashMap::new();
    let mut titles = Vec::new();
    let mut identities = Vec::new();
    for (key, entry) in &distinct {
        if existing.contains_key(key) {
            continue;
        }
        let ext = j_opt_i32(entry, "external_series_identity_id");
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
    let mut allocated = Vec::new();
    if !titles.is_empty() {
        // Reserve identifiers without creating active threads or mapping records.
        // Rejected and reused occurrences must not need a DELETE, which archives history.
        let rows = tx.run_query(
            "SELECT u.name, u.ext, nextval(pg_get_serial_sequence('threads','id'))::int, e.provider, e.external_id
             FROM unnest($1::text[], $2::int[]) AS u(name,ext)
             LEFT JOIN external_identities e ON e.id=u.ext AND e.entity_type='series'",
            &[&titles, &identities],
        ).await.map_err(failure)?;
        let mut by_name = HashMap::new();
        for row in rows {
            let title: String = row.get(0);
            let id: i32 = row.get(2);
            let provider: Option<String> = row.get(3);
            let external: Option<String> = row.get(4);
            let volume = provider
                .zip(external)
                .map(|(provider, external)| super::super::normalize_volume(&provider, &external));
            by_name.insert(title.clone(), id);
            allocated.push(Pending {
                id,
                title,
                identity: row.get(1),
                volume,
            });
        }
        for (key, name) in pending {
            let id = by_name
                .get(&name)
                .ok_or_else(|| CommitErr::Unexpected("missing reserved thread".into()))?;
            existing.insert(key, *id);
        }
    }
    Ok((keys.iter().map(|key| existing[key]).collect(), allocated))
}
