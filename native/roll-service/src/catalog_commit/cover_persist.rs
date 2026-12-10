//! Cover persistence and truthful per-row outcomes for approved series-mapping
//! rows (#6346).
//!
//! A series-mapping commit is durable even when ComicVine has no artwork for
//! one of the approved issues. This module reuses the single bounded cover
//! hydration path from [`crate::issue_cover`] to fill whatever art the provider
//! can return in batched requests, never one request per issue, and classifies
//! every applied row as saved, unchanged or unresolved. A missing cover is a
//! reported row outcome, never a rolled-back identity and never a generic
//! commit failure.

use crate::{
    comicvine_limits::ComicVineLimits,
    comicvine_provider,
    issue_cover::{cover_from_metadata, fetch_cover_patches},
    outbound::OutboundHttp,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
    time::Duration,
};

/// The provider has no key configured, so no cover request was attempted.
pub(crate) const COVER_REASON_PROVIDER_NOT_CONFIGURED: &str = "provider_not_configured";
/// The provider answered but had no usable image for this issue.
pub(crate) const COVER_REASON_PROVIDER_NO_ARTWORK: &str = "provider_has_no_artwork";
/// Hydration hit its bounded selection limit before this row was considered.
pub(crate) const COVER_REASON_HYDRATION_LIMIT: &str = "cover_hydration_limit";
/// Hydration's time budget expired before the provider answered this row.
pub(crate) const COVER_REASON_HYDRATION_TIMEOUT: &str = "hydration_timeout";

/// One applied approved row's cover result.
///
/// `saved` means this commit stored usable art (new or replaced); `unchanged`
/// means the same art was already stored; `unresolved` means the identity is
/// confirmed but no usable art exists yet, with `reason_code` explaining why it
/// is not a generic failure.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CoverOutcomeStatus {
    Saved,
    Unchanged,
    Unresolved,
}

/// Per-row cover outcome returned beside the durable commit receipt.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, utoipa::ToSchema)]
pub struct CoverOutcome {
    pub row_id: String,
    pub issue_id: Option<i32>,
    pub thread_id: Option<i32>,
    pub status: CoverOutcomeStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason_code: Option<String>,
}

fn row_int(row: &Value, key: &str) -> Option<i32> {
    row.get(key)
        .and_then(Value::as_i64)
        .and_then(|value| i32::try_from(value).ok())
}

fn row_cover(row: &Value) -> Option<&str> {
    for key in ["_provider_metadata", "_identity_metadata"] {
        if let Some(cover) = row.get(key).and_then(cover_from_metadata) {
            return Some(cover);
        }
    }
    None
}

fn mark_reason(row: &mut Value, reason: &str) {
    if let Some(map) = row.as_object_mut() {
        map.insert("_cover_reason".to_owned(), Value::String(reason.to_owned()));
    }
}

/// Merge a provider cover patch into the row's verified roster metadata
/// without dropping any field the roster already supplied.
fn merge_cover_patch(row: &mut Value, patch: &Value) {
    let Some(patch) = patch.as_object() else {
        return;
    };
    let Some(map) = row.as_object_mut() else {
        return;
    };
    let mut metadata = map
        .get("_provider_metadata")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (key, value) in patch {
        if value.is_null() || value.as_str().is_some_and(str::is_empty) {
            continue;
        }
        metadata.insert(key.clone(), value.clone());
    }
    map.insert("_provider_metadata".to_owned(), Value::Object(metadata));
}

/// Fill missing covers for approved rows through the shared bounded ComicVine
/// issue-list path. One request per chunk, never one per issue. Provider
/// failure, absent art or an expired `budget` leaves the confirmed identity
/// intact and records a row reason, so a slow provider can never delay the
/// durable commit past the request deadline (#6346).
pub(crate) async fn hydrate_approved_covers(
    limits: &ComicVineLimits,
    outbound: &Arc<dyn OutboundHttp>,
    rows: &mut [Value],
    budget: Duration,
) {
    let mut targets: Vec<(String, usize)> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for (index, row) in rows.iter_mut().enumerate() {
        if row_cover(row).is_some() {
            continue;
        }
        let external_id = row
            .get("external_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        let Some(external_id) = external_id else {
            mark_reason(row, COVER_REASON_PROVIDER_NO_ARTWORK);
            continue;
        };
        if !seen.insert(external_id.clone()) {
            continue;
        }
        targets.push((external_id, index));
    }
    if targets.is_empty() {
        return;
    }
    if comicvine_provider::provider_api_key().is_none() {
        for (_, index) in targets {
            mark_reason(&mut rows[index], COVER_REASON_PROVIDER_NOT_CONFIGURED);
        }
        return;
    }

    // The shared hydrator owns the 2000-issue bound and 100-id chunking. Rows
    // past the bound keep their identity and are reported as unresolved.
    let requested: Vec<String> = targets.iter().map(|(id, _)| id.clone()).collect();
    let bounded: BTreeSet<String> = crate::issue_cover::cover_id_chunks(&requested)
        .into_iter()
        .flatten()
        .collect();
    // The whole batch runs under one deadline. Each provider exchange is
    // already capped by the provider timeout, but up to 20 chunks would
    // otherwise add up well past the request deadline before the durable
    // write; the budget keeps the commit inside it (#6346).
    let patches: HashMap<String, Value> =
        match tokio::time::timeout(budget, fetch_cover_patches(limits, outbound, &requested)).await
        {
            Ok(patches) => patches.into_iter().collect(),
            Err(_) => {
                // The budget expired: merge no patch, but every in-bounds row is
                // still marked attempted so the exact-issue retry path can finish
                // the cover later, and each row reports its own timeout reason
                // instead of a generic failure.
                for (external_id, index) in &targets {
                    if bounded.contains(external_id) {
                        if let Some(map) = rows[*index].as_object_mut() {
                            map.insert("_cover_attempted".to_owned(), Value::Bool(true));
                        }
                        mark_reason(&mut rows[*index], COVER_REASON_HYDRATION_TIMEOUT);
                    } else {
                        mark_reason(&mut rows[*index], COVER_REASON_HYDRATION_LIMIT);
                    }
                }
                return;
            }
        };

    for (external_id, index) in targets {
        let within_bound = bounded.contains(&external_id);
        if within_bound {
            if let Some(map) = rows[index].as_object_mut() {
                map.insert("_cover_attempted".to_owned(), Value::Bool(true));
            }
        }
        match patches.get(&external_id) {
            Some(patch) => merge_cover_patch(&mut rows[index], patch),
            None if within_bound => mark_reason(&mut rows[index], COVER_REASON_PROVIDER_NO_ARTWORK),
            None => mark_reason(&mut rows[index], COVER_REASON_HYDRATION_LIMIT),
        }
    }
}

/// Classify one applied row from its persisted metadata and the metadata that
/// existed before the commit. The result is derived from what was stored, not
/// from what the provider was expected to return.
pub(crate) fn cover_outcome(
    row: &Value,
    previous: Option<&Value>,
    persisted: &Value,
) -> CoverOutcome {
    let previous_cover = previous.and_then(cover_from_metadata);
    let persisted_cover = cover_from_metadata(persisted);
    let status = match persisted_cover {
        Some(cover) if previous_cover == Some(cover) => CoverOutcomeStatus::Unchanged,
        Some(_) => CoverOutcomeStatus::Saved,
        None => CoverOutcomeStatus::Unresolved,
    };
    let reason_code = (status == CoverOutcomeStatus::Unresolved).then(|| {
        row.get("_cover_reason")
            .and_then(Value::as_str)
            .unwrap_or(COVER_REASON_PROVIDER_NO_ARTWORK)
            .to_owned()
    });
    CoverOutcome {
        row_id: row
            .get("row_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        issue_id: row_int(row, "issue_id"),
        thread_id: row_int(row, "thread_id"),
        status,
        reason_code,
    }
}

/// Record the persisted cover result for one applied row.
///
/// `returned` is the identity metadata the upsert persisted. `enriched` is the
/// metadata written when a concurrent insert won the upsert between the
/// batched read and this row's write, and this row's roster filled that row's
/// gaps (#6346). The outcome follows the durable value, so a cover this commit
/// actually wrote is never reported as unresolved.
pub(crate) fn record_cover_outcome(
    outcomes: &mut Vec<CoverOutcome>,
    row: &Value,
    previous: Option<&Value>,
    returned: Value,
    enriched: Option<Value>,
) {
    let persisted = enriched.unwrap_or(returned);
    outcomes.push(cover_outcome(row, previous, &persisted));
}

/// Issues whose cover was missing and for which a bounded provider attempt
/// actually ran. A row that already had art needed no hydration.
pub(crate) fn hydration_queued_issue_ids(rows: &[Value]) -> Vec<i32> {
    let mut ids: Vec<i32> = rows
        .iter()
        .filter(|row| {
            row.get("_cover_attempted")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .filter_map(|row| row_int(row, "issue_id"))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn hydration_budget_timeout_marks_rows_without_dropping_identities() {
        // A provider that never answers must not delay the durable commit:
        // when the budget expires every in-bounds row keeps its identity,
        // is queued for the exact-issue retry path and reports its own
        // timeout reason instead of a generic failure (#6346).
        let previous = std::env::var("COMICVINE_API_KEY").ok();
        std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
        let fake = Arc::new(crate::outbound::RecordingFakeOutbound::new());
        fake.push_hang();
        let outbound: Arc<dyn OutboundHttp> = fake.clone();
        let mut rows = vec![
            json!({"row_id": "issue:1", "issue_id": 1, "external_id": "42"}),
            json!({"row_id": "issue:2", "issue_id": 2, "external_id": "43"}),
        ];
        hydrate_approved_covers(
            &ComicVineLimits::default(),
            &outbound,
            &mut rows,
            Duration::ZERO,
        )
        .await;
        match previous {
            Some(value) => std::env::set_var("COMICVINE_API_KEY", value),
            None => std::env::remove_var("COMICVINE_API_KEY"),
        }
        for row in &rows {
            assert_eq!(row["_cover_reason"], json!(COVER_REASON_HYDRATION_TIMEOUT));
            assert_eq!(row["_cover_attempted"], json!(true));
            assert!(
                row.get("_provider_metadata").is_none(),
                "no patch may be merged after the budget expired: {row}"
            );
        }
        assert_eq!(hydration_queued_issue_ids(&rows), vec![1, 2]);
        assert_eq!(
            fake.calls().len(),
            1,
            "one batched request, never per issue"
        );
    }

    #[test]
    fn cover_outcomes_distinguish_saved_unchanged_and_unresolved() {
        let row = json!({"row_id": "issue:1", "issue_id": 1, "thread_id": 7});
        let previous = json!({"primary_image": "https://example.test/old.jpg"});
        let persisted_same = json!({"primary_image": "https://example.test/old.jpg"});
        assert_eq!(
            cover_outcome(&row, Some(&previous), &persisted_same).status,
            CoverOutcomeStatus::Unchanged
        );
        let persisted_new = json!({"primary_image": "https://example.test/new.jpg"});
        assert_eq!(
            cover_outcome(&row, Some(&previous), &persisted_new).status,
            CoverOutcomeStatus::Saved
        );
        let mut unresolved_row = row.clone();
        unresolved_row["_cover_reason"] = json!(COVER_REASON_PROVIDER_NO_ARTWORK);
        let outcome = cover_outcome(&unresolved_row, None, &json!({}));
        assert_eq!(outcome.status, CoverOutcomeStatus::Unresolved);
        assert_eq!(
            outcome.reason_code.as_deref(),
            Some(COVER_REASON_PROVIDER_NO_ARTWORK)
        );
    }

    #[test]
    fn cover_written_when_a_concurrent_insert_won_is_reported_as_saved() {
        // #6346: a concurrent insert can win the identity upsert between the
        // batched read and this row's write. The commit then fills that row's
        // gaps from this row's roster metadata, so the outcome must follow the
        // durable value or a cover this commit wrote reads as unresolved.
        let row = json!({
            "row_id": "issue:1",
            "issue_id": 1,
            "thread_id": 7,
            "_provider_metadata": {"primary_image": "https://example.test/enriched.jpg"}
        });
        let mut outcomes = Vec::new();
        record_cover_outcome(
            &mut outcomes,
            &row,
            None,
            json!({"issue_number": "1"}),
            Some(json!({"issue_number": "1",
                       "primary_image": "https://example.test/enriched.jpg"})),
        );
        assert_eq!(outcomes[0].status, CoverOutcomeStatus::Saved);
        assert_eq!(outcomes[0].reason_code, None);

        // The same row without the enrichment write stays unresolved.
        let mut unresolved = Vec::new();
        record_cover_outcome(
            &mut unresolved,
            &row,
            None,
            json!({"issue_number": "1"}),
            None,
        );
        assert_eq!(unresolved[0].status, CoverOutcomeStatus::Unresolved);
    }

    #[test]
    fn roster_cover_patch_preserves_existing_fields() {
        let mut row = json!({"_provider_metadata": {"issue_number": "1", "volume": {"id": "9"}}});
        merge_cover_patch(
            &mut row,
            &json!({"primary_image": "https://example.test/cover.jpg"}),
        );
        assert_eq!(
            row["_provider_metadata"]["primary_image"],
            json!("https://example.test/cover.jpg")
        );
        assert_eq!(row["_provider_metadata"]["issue_number"], json!("1"));
        assert_eq!(row["_provider_metadata"]["volume"]["id"], json!("9"));
    }

    #[test]
    fn null_or_empty_provider_patch_never_erases_art() {
        let mut row =
            json!({"_provider_metadata": {"primary_image": "https://example.test/kept.jpg"}});
        merge_cover_patch(&mut row, &json!({"primary_image": ""}));
        assert_eq!(
            row["_provider_metadata"]["primary_image"],
            json!("https://example.test/kept.jpg")
        );
    }
}
