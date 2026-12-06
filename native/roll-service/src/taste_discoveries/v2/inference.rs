//! Reader-scoped taste-signal inference (#6273).
//!
//! `taste_signals` was originally populated by a Python inference/recompute
//! service that never reached a live caller and was deleted as dead code
//! (#5473). The Rust port carried only the read, dismiss and verdict paths, so
//! the Roll discovery card read rows that nothing wrote and could never appear.
//! This module restores the writer on the canonical Rust path: the discovery
//! listing recomputes the reader's creator-affinity signals from their own
//! effective ratings before ranking them.
//!
//! Derivation rules (all bounded, owner-scoped, set-based):
//!
//! * Evidence is the reader's latest effective rating per owned issue
//!   (`events.type = 'rate'`, undone events excluded, duplicate-merged issues
//!   excluded) — the same population the canonical creator analytics use.
//! * A creator qualifies only through a confirmed ComicVine credit on one of
//!   those issues and only in a headline role. Generic/other roles are not
//!   interpreted as a taste.
//! * `affinity_estimate` measures the creator's mean rating against the
//!   reader's own mean rating and maps the delta onto the stored [-1, 1]
//!   range: `(mean_r - reader_mean) / 2`, clamped. There is no invented or
//!   absolute opinion; a creator rated like the reader's average is neutral.
//! * `confidence` is the sample-size confidence `min(1, n / 5)`.
//! * `distinct_thread_count` counts distinct owned series, so one series can
//!   never satisfy the diversity gate.
//! * Rows the reader already judged (`user_verdict`) are never rewritten, and
//!   prompting/dismissal timestamps are preserved across recompute.
//!
//! The recompute is skipped entirely when the reader has no effective rating,
//! so an untouched library never touches the table.

use crate::{db, ApiError};
use std::collections::HashMap;

/// Headline creator roles, ordered by canonical priority. Mirrors
/// `creators_v2::HEADLINE_ROLES`; a creator credited in several roles is
/// presented once, under the role that carries the most rated evidence.
const HEADLINE_ROLES: &[&str] = &[
    "writer", "artist", "penciler", "inker", "colorist", "letterer",
];

/// Rated issues that make the confidence estimate full.
const CONFIDENCE_FULL_EVIDENCE: f64 = 5.0;

/// Half-width of the 1-5 star rating scale: the largest possible delta between
/// a creator's mean and the reader's mean maps to the extreme affinity.
const RATING_SCALE_HALF_WIDTH: f64 = 2.0;

/// Number of effective ratings and the reader's mean rating.
const BASELINE_SQL: &str = "WITH rated AS ( \
     SELECT DISTINCT ON (ev.issue_id) ev.issue_id::bigint AS issue_id, ev.rating::float8 AS rating \
     FROM events ev \
     JOIN issues i ON i.id = ev.issue_id \
     JOIN threads t ON t.id = i.thread_id \
     WHERE t.user_id = $1 AND ev.type = 'rate' AND ev.issue_id IS NOT NULL \
           AND ev.rating IS NOT NULL \
           AND ev.context->>'undone_by_snapshot_id' IS NULL \
           AND i.merged_into_issue_id IS NULL \
     ORDER BY ev.issue_id, ev.timestamp DESC, ev.id DESC) \
     SELECT COALESCE(AVG(rating), 0)::float8, COUNT(*)::bigint FROM rated";

/// Per headline-role aggregates for creators credited on the reader's rated
/// issues. One row per (creator, role); the caller picks one role per creator.
const CREDITED_STATS_SQL: &str = "WITH rated AS ( \
     SELECT DISTINCT ON (ev.issue_id) ev.issue_id::bigint AS issue_id, ev.rating::float8 AS rating \
     FROM events ev \
     JOIN issues i ON i.id = ev.issue_id \
     JOIN threads t ON t.id = i.thread_id \
     WHERE t.user_id = $1 AND ev.type = 'rate' AND ev.issue_id IS NOT NULL \
           AND ev.rating IS NOT NULL \
           AND ev.context->>'undone_by_snapshot_id' IS NULL \
           AND i.merged_into_issue_id IS NULL \
     ORDER BY ev.issue_id, ev.timestamp DESC, ev.id DESC), \
     credited AS ( \
     SELECT r.issue_id, r.rating, i.thread_id::bigint AS thread_id, \
            COALESCE(NULLIF(ltrim(c->>'id', '0'), ''), '0') AS creator_key, \
            btrim(c->>'name', E' \\t\\r\\n') AS display_name, \
            lower(btrim(role_text)) AS role \
     FROM rated r \
     JOIN issues i ON i.id = r.issue_id \
     JOIN issue_external_identity_mappings m ON m.issue_id = i.id AND m.status = 'confirmed' \
     JOIN external_identities e ON e.id = m.external_identity_id AND e.provider = 'comicvine' \
     CROSS JOIN LATERAL jsonb_array_elements( \
         CASE WHEN jsonb_typeof(e.metadata_json::jsonb->'creator_credits') = 'array' \
              THEN e.metadata_json::jsonb->'creator_credits' ELSE '[]'::jsonb END) c \
     CROSS JOIN LATERAL jsonb_array_elements_text( \
         CASE WHEN jsonb_typeof(c->'role') = 'array' THEN c->'role' \
              WHEN jsonb_typeof(c->'role') = 'string' \
                   THEN to_jsonb(regexp_split_to_array(c->>'role', ',')) \
              ELSE '[]'::jsonb END) AS role_text \
     WHERE jsonb_typeof(c) = 'object' \
           AND jsonb_typeof(c->'name') = 'string' \
           AND btrim(c->>'name', E' \\t\\r\\n') <> '' \
           AND ((jsonb_typeof(c->'id') = 'number' AND c->>'id' ~ '^-?[0-9]{1,18}$') \
                OR (jsonb_typeof(c->'id') = 'string' AND c->>'id' ~ '^[0-9]{1,18}$')) \
           AND lower(btrim(role_text)) = ANY($2::text[])) \
     SELECT creator_key, display_name, role, \
            COUNT(DISTINCT issue_id)::bigint AS evidence_count, \
            COUNT(DISTINCT thread_id)::bigint AS distinct_thread_count, \
            AVG(rating)::float8 AS mean_rating \
     FROM credited \
     GROUP BY creator_key, display_name, role \
     ORDER BY creator_key, display_name, role";

/// One bounded statement writes every derived signal. `user_verdict IS NULL`
/// keeps an explicit reader judgment authoritative; `prompt_suppressed_until`,
/// `last_prompted_at` and `first_observed_at` are never rewritten.
const UPSERT_SQL: &str = "INSERT INTO taste_signals \
     (user_id, signal_type, external_key, display_name, affinity_estimate, evidence_count, \
      distinct_thread_count, confidence, first_observed_at, last_observed_at, created_at, updated_at) \
     SELECT $1, 'creator', s.external_key, s.display_name, s.affinity, s.evidence_count, \
            s.distinct_thread_count, s.confidence, NOW(), NOW(), NOW(), NOW() \
     FROM unnest($2::text[], $3::text[], $4::float8[], $5::int[], $6::int[], $7::float8[]) \
          AS s(external_key, display_name, affinity, evidence_count, distinct_thread_count, confidence) \
     ON CONFLICT ON CONSTRAINT uq_taste_signal_user_key DO UPDATE \
     SET display_name = EXCLUDED.display_name, \
         affinity_estimate = EXCLUDED.affinity_estimate, \
         evidence_count = EXCLUDED.evidence_count, \
         distinct_thread_count = EXCLUDED.distinct_thread_count, \
         confidence = EXCLUDED.confidence, \
         last_observed_at = EXCLUDED.last_observed_at, \
         updated_at = NOW() \
     WHERE taste_signals.user_verdict IS NULL";

/// Evidence that no longer supports a creator is zeroed rather than deleted, so
/// a stored verdict, dismissal and first-observation provenance survive.
const RETIRE_SQL: &str = "UPDATE taste_signals \
     SET affinity_estimate = 0, confidence = 0, evidence_count = 0, \
         distinct_thread_count = 0, updated_at = NOW() \
     WHERE user_id = $1 AND user_verdict IS NULL AND signal_type = 'creator' \
           AND external_key <> ALL($2::text[]) \
           AND (evidence_count <> 0 OR confidence <> 0 OR affinity_estimate <> 0)";

/// Aggregated evidence for one (creator, headline role) pair.
#[derive(Debug, Clone)]
struct CreditedStat {
    creator_key: String,
    display_name: String,
    role: String,
    evidence_count: i32,
    distinct_thread_count: i32,
    mean_rating: f64,
}

/// One derived signal ready to be persisted.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DerivedSignal {
    external_key: String,
    display_name: String,
    affinity: f64,
    confidence: f64,
    evidence_count: i32,
    distinct_thread_count: i32,
}

/// Rank of a headline role; lower ranks win ties.
fn role_rank(role: &str) -> Option<usize> {
    HEADLINE_ROLES
        .iter()
        .position(|candidate| *candidate == role)
}

/// Creator mean measured against the reader's own mean, on the stored [-1, 1]
/// affinity range.
fn affinity_for(mean_rating: f64, baseline: f64) -> f64 {
    ((mean_rating - baseline) / RATING_SCALE_HALF_WIDTH).clamp(-1.0, 1.0)
}

/// Sample-size confidence in [0, 1]; five rated issues is full confidence.
fn confidence_for(evidence_count: i32) -> f64 {
    (f64::from(evidence_count) / CONFIDENCE_FULL_EVIDENCE).clamp(0.0, 1.0)
}

/// Stable wire key. Three colon-separated segments mark a role-specific creator
/// signal, which the listing's generic/role-specific dedup understands.
fn signal_key(creator_key: &str, role: &str) -> String {
    format!("creator:{role}:{creator_key}")
}

/// Pick one headline role per creator and turn the aggregates into signals.
///
/// A creator credited on the same issue in several headline roles keeps the
/// role with the most rated evidence (ties fall to the canonical role order,
/// then the display name) so the reader sees one honest statement per creator.
fn build_signals(stats: Vec<CreditedStat>, baseline: f64) -> Vec<DerivedSignal> {
    let mut selected: HashMap<String, CreditedStat> = HashMap::new();
    for stat in stats {
        if stat.evidence_count <= 0 || stat.display_name.trim().is_empty() {
            continue;
        }
        let Some(rank) = role_rank(&stat.role) else {
            continue;
        };
        let better = match selected.get(&stat.creator_key) {
            None => true,
            Some(current) => {
                let current_rank = role_rank(&current.role).unwrap_or(usize::MAX);
                (stat.evidence_count, usize::MAX - rank, &stat.display_name)
                    > (
                        current.evidence_count,
                        usize::MAX - current_rank,
                        &current.display_name,
                    )
            }
        };
        if better {
            selected.insert(stat.creator_key.clone(), stat);
        }
    }

    let mut signals: Vec<DerivedSignal> = selected
        .into_values()
        .map(|stat| DerivedSignal {
            external_key: signal_key(&stat.creator_key, &stat.role),
            display_name: stat.display_name,
            affinity: affinity_for(stat.mean_rating, baseline),
            confidence: confidence_for(stat.evidence_count),
            evidence_count: stat.evidence_count,
            distinct_thread_count: stat.distinct_thread_count,
        })
        .collect();
    signals.sort_by(|left, right| left.external_key.cmp(&right.external_key));
    signals
}

/// Recompute the reader's derived creator signals from their own ratings.
///
/// Three bounded statements at most: baseline, credited aggregates, and the
/// single unnest upsert plus the retire sweep. Returns without writing when the
/// reader has no effective rating.
pub(crate) async fn recompute(
    connection: &deadpool_postgres::Object,
    user_id: i32,
) -> Result<(), ApiError> {
    let baseline_row = connection
        .query_one(BASELINE_SQL, &[&user_id])
        .await
        .map_err(db::query_error)?;
    let baseline: f64 = baseline_row.try_get(0).map_err(db::query_error)?;
    let rated_count: i64 = baseline_row.try_get(1).map_err(db::query_error)?;
    if rated_count <= 0 {
        return Ok(());
    }

    let roles: Vec<String> = HEADLINE_ROLES.iter().map(|role| role.to_string()).collect();
    let stats: Vec<CreditedStat> = connection
        .query(CREDITED_STATS_SQL, &[&user_id, &roles])
        .await
        .map_err(db::query_error)?
        .iter()
        .map(|row| {
            Ok(CreditedStat {
                creator_key: row.try_get(0).map_err(db::query_error)?,
                display_name: row.try_get(1).map_err(db::query_error)?,
                role: row.try_get(2).map_err(db::query_error)?,
                evidence_count: to_i32(row.try_get(3).map_err(db::query_error)?),
                distinct_thread_count: to_i32(row.try_get(4).map_err(db::query_error)?),
                mean_rating: row.try_get(5).map_err(db::query_error)?,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;

    let signals = build_signals(stats, baseline);
    if signals.is_empty() {
        return Ok(());
    }

    let keys: Vec<String> = signals
        .iter()
        .map(|signal| signal.external_key.clone())
        .collect();
    let names: Vec<String> = signals
        .iter()
        .map(|signal| signal.display_name.clone())
        .collect();
    let affinities: Vec<f64> = signals.iter().map(|signal| signal.affinity).collect();
    let evidence: Vec<i32> = signals.iter().map(|signal| signal.evidence_count).collect();
    let threads: Vec<i32> = signals
        .iter()
        .map(|signal| signal.distinct_thread_count)
        .collect();
    let confidences: Vec<f64> = signals.iter().map(|signal| signal.confidence).collect();

    connection
        .execute(
            UPSERT_SQL,
            &[
                &user_id,
                &keys,
                &names,
                &affinities,
                &evidence,
                &threads,
                &confidences,
            ],
        )
        .await
        .map_err(db::query_error)?;
    connection
        .execute(RETIRE_SQL, &[&user_id, &keys])
        .await
        .map_err(db::query_error)?;
    Ok(())
}

/// PostgreSQL `count(*)::bigint` narrowed to the stored `int` column width.
fn to_i32(value: i64) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests;
