use super::write::failure;
use super::{j_opt_i32, j_str, CommitErr, JsonValue};
use crate::issue_identity::{CollectionGuardState, DbExec};
use std::collections::{HashMap, HashSet};
type Entry = serde_json::Map<String, JsonValue>;

#[derive(Clone, Hash, PartialEq, Eq)]
enum Key {
    Mapped(i32),
    Title(String, Option<i32>),
}

const TITLE_LIMIT: usize = 200;
// Every formatted title retains this many leading characters before any year
// and run suffix, including the largest possible i32 year and usize run.
const RUN_BUCKET_LIMIT: usize = 150;

fn source_title(source: &str) -> &str {
    let mut base = source.trim();
    while let Some(rest) = base.strip_prefix("CBL:") {
        base = rest.trim_start();
    }
    if base.is_empty() {
        "Untitled series"
    } else {
        base
    }
}

fn source_year(e: &Entry) -> Option<i32> {
    j_opt_i32(e, "volume_year").filter(|&year| year > 0)
}

fn title(e: &Entry, run: usize) -> String {
    let source = j_str(e, "series_name");
    let base = source_title(&source);
    let mut suffix = source_year(e)
        .map(|year| format!(" ({year})"))
        .unwrap_or_default();
    if run > 1 {
        suffix.push_str(&format!(" (run {run})"));
    }
    capped_title(base, &suffix)
}

fn capped_title(base: &str, suffix: &str) -> String {
    let prefix: String = base
        .chars()
        .take(TITLE_LIMIT.saturating_sub(suffix.len()))
        .collect();
    format!("{}{suffix}", prefix.trim_end())
}

// Read the precise former title for title-key compatibility. Never use it
// for a new thread or to confirm any provider identity.
fn legacy_title(e: &Entry) -> String {
    let suffix = j_opt_i32(e, "volume_year")
        .map(|year| format!(" ({year})"))
        .unwrap_or_default();
    capped_title(&format!("CBL: {}", j_str(e, "series_name")), &suffix)
}

fn run_number(name: &str) -> Option<usize> {
    let (_, suffix) = name.rsplit_once(" (run ")?;
    let run = suffix.strip_suffix(')')?.parse().ok()?;
    (run > 1).then_some(run)
}

fn run_bucket(name: &str) -> String {
    name.split(' ')
        .next()
        .unwrap_or_default()
        .chars()
        .take(RUN_BUCKET_LIMIT)
        .collect()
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
) -> Result<Vec<i32>, CommitErr> {
    if pending.is_empty() {
        return Ok(Vec::new());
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
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = tx.run_query(
        "WITH input AS (
               SELECT * FROM unnest($1::int[], $2::text[], $3::int[]) AS u(id,name,ext)
             ), added AS (
               INSERT INTO threads(id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
               SELECT id,$4,name,0,0,'active',0,'not_started',NOW() FROM input
               RETURNING id
             ), mapped AS (
               INSERT INTO thread_external_series_mappings(thread_id,external_identity_id,status,evidence_source,created_at,updated_at)
               SELECT id,ext,'confirmed','cbl_adoption_commit',NOW(),NOW()
               FROM added JOIN input USING (id) WHERE ext IS NOT NULL
             )
             SELECT id FROM added ORDER BY id",
        &[&ids, &titles, &identities, &user],
    ).await.map_err(failure)?;
    Ok(rows.into_iter().map(|row| row.get(0)).collect())
}

pub(super) async fn resolve(
    tx: &impl DbExec,
    user: i32,
    entries: &[&Entry],
    previous_source_issue_ids: &[i32],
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
        let key = ext.map(Key::Mapped).unwrap_or_else(|| {
            Key::Title(
                source_title(&j_str(entry, "series_name")).to_owned(),
                source_year(entry),
            )
        });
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
    // Lock only possible title occupants and explicitly mapped candidates
    // under the reader queue lock, not the whole library. A run bucket
    // prefilters existing suffixes; allocation still uses exact title equality.
    let mut primary_names = HashSet::new();
    let mut legacy_names = HashSet::new();
    let mut run_buckets = HashSet::new();
    let mut title_key_counts = HashMap::<String, usize>::new();
    for (key, entry) in &distinct {
        let name = title(entry, 1);
        run_buckets.insert(run_bucket(&name));
        if matches!(key, Key::Title(..)) {
            *title_key_counts.entry(name.clone()).or_default() += 1;
            legacy_names.insert(legacy_title(entry));
        }
        primary_names.insert(name);
    }
    let exact_titles: Vec<_> = primary_names.union(&legacy_names).cloned().collect();
    let run_buckets: Vec<_> = run_buckets.into_iter().collect();
    let mapped_ids: Vec<i32> = distinct
        .iter()
        .filter_map(|(key, _)| match key {
            Key::Mapped(ext) => Some(*ext),
            Key::Title(..) => None,
        })
        .collect();
    let mut existing = HashMap::new();
    let mut title_candidates = HashMap::new();
    let mut candidate_runs = HashMap::<String, Vec<(usize, String, i32)>>::new();
    let mut used = HashSet::new();
    for row in tx
        .run_query(
            "SELECT t.id,t.title,m.external_identity_id,
              t.catalog_series_id IS NULL AND t.global_series_mapping_id IS NULL
                AND NOT EXISTS (SELECT 1 FROM thread_external_series_mappings mm
                                WHERE mm.thread_id=t.id AND mm.status='confirmed')
                AND (t.title LIKE 'CBL: %' OR t.title='CBL:' OR EXISTS (
                    SELECT 1 FROM issues i
                    WHERE i.thread_id=t.id AND i.merged_into_issue_id IS NULL AND (
                      i.id=ANY($6) OR EXISTS (SELECT 1 FROM issue_external_identity_mappings im
                        WHERE im.issue_id=i.id AND im.status='confirmed'
                          AND im.evidence_source='cbl_adoption_commit')
                    )
                )) AS title_key_candidate
             FROM threads t LEFT JOIN thread_external_series_mappings m
               ON m.thread_id=t.id AND m.external_identity_id=ANY($2) AND m.status='confirmed'
             WHERE t.user_id=$1 AND (
               t.title=ANY($3)
               OR (left(split_part(t.title,' ',1),$5)=ANY($4)
                   AND t.title ~ ' [(]run [0-9]+[)]$')
               OR m.external_identity_id IS NOT NULL
             ) ORDER BY t.id FOR UPDATE OF t",
            &[
                &user,
                &mapped_ids,
                &exact_titles,
                &run_buckets,
                &(RUN_BUCKET_LIMIT as i32),
                &previous_source_issue_ids,
            ],
        )
        .await
        .map_err(failure)?
    {
        let id: i32 = row.get(0);
        let name: String = row.get(1);
        used.insert(name.clone());
        if row.get::<_, bool>(3) {
            if let Some(run) = run_number(&name) {
                candidate_runs
                    .entry(run_bucket(&name))
                    .or_default()
                    .push((run, name.clone(), id));
            }
            title_candidates
                .entry(name)
                .and_modify(|candidate| {
                    if *candidate != Some(id) {
                        *candidate = None;
                    }
                })
                .or_insert(Some(id));
        }
        if let Some(ext) = row.get::<_, Option<i32>>(2) {
            existing.entry(Key::Mapped(ext)).or_insert(id);
        }
    }
    for (key, entry) in &distinct {
        if !matches!(key, Key::Title(..)) {
            continue;
        }
        let name = title(entry, 1);
        // Two different unresolved sources can share a truncated display
        // title. Do not attach either to an ambiguous title-only match.
        if title_key_counts.get(&name).copied() != Some(1) {
            continue;
        }
        let possible_run = || {
            let mut matches = candidate_runs
                .get(&run_bucket(&name))?
                .iter()
                .filter(|(run, candidate, _)| title(entry, *run) == *candidate)
                .map(|(_, _, id)| *id);
            let id = matches.next()?;
            matches.next().is_none().then_some(id)
        };
        if let Some(id) = title_candidates
            .get(&name)
            .copied()
            .flatten()
            .or_else(|| {
                title_candidates
                    .get(&legacy_title(entry))
                    .copied()
                    .flatten()
            })
            .or_else(possible_run)
        {
            existing.insert(key.clone(), id);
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
