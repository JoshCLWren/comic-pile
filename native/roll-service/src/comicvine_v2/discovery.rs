//! Explainable candidate discovery for the ComicVine series search (#6348).
//!
//! The HTTP handler lives in the parent module; this module owns the
//! owned-issue context load and the evidence ranking that turns raw provider
//! rows into a ranked, human-explained candidate list.

use std::sync::Arc;

use serde_json::Value;

use crate::{
    comicvine_matching::{MatchIssue, ProviderIssue},
    db, AppState,
};

use super::{
    coerce_provider_int, first_truthy, python_str, ComicVineSeriesResult, DiscoveryExplanation,
};

/// Local issue context used to rank provider volumes (#6348). Loaded from the
/// database only when the caller supplies `issue_id`, and only for the
/// authenticated owner.
pub(super) struct DiscoveryContext {
    pub(super) issue: MatchIssue,
}

/// Load the local series title, confirmed sibling volume IDs, known aliases,
/// publisher/start year and CBL source volume IDs for one owned issue.
///
/// Any database failure degrades to an unranked provider search: discovery is
/// an explanation surface, never a reason to fail an otherwise valid search.
pub(super) async fn load_discovery_context(
    state: &Arc<AppState>,
    user_id: i32,
    issue_id: i32,
) -> Option<DiscoveryContext> {
    let connection = db::checkout(state).await.ok()?;
    let row = connection
        .query_opt(
            "SELECT i.issue_number, i.thread_id, t.title
             FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE i.id = $1 AND t.user_id = $2",
            &[&issue_id, &user_id],
        )
        .await
        .ok()
        .flatten()?;
    let issue_number: String = row.get(0);
    let thread_id: i32 = row.get(1);
    let series_name: String = row.get(2);

    let mut publisher = None;
    let mut start_year = None;
    let mut aliases = Vec::new();
    let mut volume_hint_ids = Vec::new();
    if let Ok(mappings) = connection
        .query(
            "SELECT e.external_id, e.metadata_json::text
             FROM thread_external_series_mappings m
             JOIN external_identities e ON e.id = m.external_identity_id
             WHERE m.thread_id = $1 AND m.status = 'confirmed'
               AND e.provider = 'comicvine' AND e.entity_type = 'series'
             ORDER BY m.id LIMIT 20",
            &[&thread_id],
        )
        .await
    {
        for mapping in mappings {
            let external_id: String = mapping.get(0);
            if let Ok(volume_id) = external_id.trim().parse::<i32>() {
                volume_hint_ids.push(volume_id);
            }
            let metadata: Value = mapping
                .get::<_, Option<String>>(1)
                .and_then(|raw| serde_json::from_str(&raw).ok())
                .unwrap_or(Value::Null);
            if publisher.is_none() {
                publisher = metadata
                    .get("publisher")
                    .and_then(|value| value.get("name"))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
            }
            if start_year.is_none() {
                start_year = metadata.get("start_year").and_then(|value| match value {
                    Value::Number(number) => number.as_i64().and_then(|n| i32::try_from(n).ok()),
                    Value::String(text) => text.trim().parse::<i32>().ok(),
                    _ => None,
                });
            }
            if aliases.is_empty() {
                aliases = crate::comicvine_discovery::provider_alias_list(metadata.get("aliases"));
            }
        }
    }
    volume_hint_ids.sort_unstable();
    volume_hint_ids.dedup();

    // CBL source entries carry provider volume hints for the same series name.
    // Match on the normalized local title and known aliases, bounded to a small
    // set so discovery never scans the whole catalog.
    let mut names: Vec<String> = std::iter::once(series_name.clone())
        .chain(aliases.iter().cloned())
        .map(|name| name.trim().to_lowercase())
        .filter(|name| !name.is_empty())
        .collect();
    names.sort();
    names.dedup();
    let mut source_volume_ids = Vec::new();
    if !names.is_empty() {
        if let Ok(entries) = connection
            .query(
                "SELECT DISTINCT e.external_id
                 FROM cbl_source_entries cse
                 JOIN external_identities e ON e.id = cse.external_series_identity_id
                 WHERE e.provider = 'comicvine' AND e.entity_type = 'series'
                   AND lower(btrim(cse.series_name)) = ANY($1::text[])
                 LIMIT 20",
                &[&names],
            )
            .await
        {
            for entry in entries {
                if let Ok(volume_id) = entry.get::<_, String>(0).trim().parse::<i32>() {
                    source_volume_ids.push(volume_id);
                }
            }
        }
    }

    Some(DiscoveryContext {
        issue: MatchIssue {
            issue_id,
            series_name,
            issue_number,
            publisher,
            start_year,
            volume_hint_ids,
            aliases,
            source_volume_ids,
        },
    })
}

/// Build a search result row from the normalized volume metadata returned by
/// [`crate::comicvine_provider::catalog_volume_roster`], used to keep an
/// already-confirmed sibling volume in the ranked list even when the literal
/// provider search does not return it (#6348).
pub(super) fn discovery_result_from_series_info(
    series_info: &Value,
    volume_id: i32,
) -> Option<ComicVineSeriesResult> {
    let name = series_info
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())?;
    Some(ComicVineSeriesResult {
        comicvine_volume_id: volume_id,
        name: name.to_owned(),
        publisher: series_info
            .get("publisher")
            .and_then(Value::as_str)
            .map(str::to_owned),
        start_year: coerce_provider_int(series_info.get("start_year")),
        issue_count: coerce_provider_int(series_info.get("count_of_issues")),
        site_detail_url: python_str(series_info.get("site_detail_url")),
        image_url: series_info
            .get("image")
            .and_then(Value::as_object)
            .and_then(|image| first_truthy(image, "medium_url", "small_url")),
        match_score: None,
        evidence: Vec::new(),
        rank: None,
    })
}

/// Rank provider search rows by explainable evidence (#6348). Results are
/// ordered strongest first and each carries its score, rank and the specific
/// tokens that produced them. A missing volume is absent from `results` only
/// because the provider did not return it; the explanation names the next
/// steps instead of implying the local series has no match.
pub(super) fn rank_search_results(
    issue: &MatchIssue,
    provider_rows: &[Value],
    extra_provider_issues: Vec<ProviderIssue>,
    results: &mut [ComicVineSeriesResult],
) -> DiscoveryExplanation {
    let provider_issues: Vec<_> = provider_rows
        .iter()
        .flat_map(crate::comicvine_discovery::discovery_issues_from_search_row)
        .chain(extra_provider_issues)
        .collect();
    let candidates = crate::comicvine_matching::discover_volume_candidates(issue, &provider_issues);
    for (index, candidate) in candidates.iter().enumerate() {
        if let Some(result) = results
            .iter_mut()
            .find(|result| result.comicvine_volume_id == candidate.comicvine_volume_id)
        {
            result.match_score = Some(candidate.score);
            result.rank = Some(index + 1);
            result.evidence = candidate.evidence.clone();
        }
    }
    results.sort_by(|left, right| {
        right
            .match_score
            .unwrap_or(0.0)
            .partial_cmp(&left.match_score.unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(left.comicvine_volume_id.cmp(&right.comicvine_volume_id))
    });
    let explanation = crate::comicvine_matching::explain_discovery(issue, &candidates);
    DiscoveryExplanation {
        issue_id: issue.issue_id,
        series_name: issue.series_name.clone(),
        ranked: true,
        reason: explanation
            .as_ref()
            .map(|explained| explained.reason.clone()),
        next_steps: explanation
            .map(|explained| explained.next_steps)
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::{search_result, ComicVineSeriesResult};
    use super::rank_search_results;
    use crate::comicvine_matching::MatchIssue;

    #[test]
    fn discovery_ranking_explains_a_confirmed_sibling_volume() {
        let issue = MatchIssue {
            issue_id: 7,
            series_name: "My X-Men reading run".to_string(),
            issue_number: "1".to_string(),
            publisher: Some("Marvel".to_string()),
            start_year: Some(1981),
            volume_hint_ids: vec![777],
            aliases: Vec::new(),
            source_volume_ids: Vec::new(),
        };
        let rows = vec![
            json!({"id": 888, "name": "Completely Different", "publisher": {"name": "Image"},
                   "start_year": "2012"}),
            json!({"id": 777, "name": "Uncanny X-Men", "publisher": {"name": "Marvel"},
                   "start_year": "1981"}),
        ];
        let mut results: Vec<ComicVineSeriesResult> =
            rows.iter().filter_map(search_result).collect();
        let explanation = rank_search_results(&issue, &rows, Vec::new(), &mut results);

        assert_eq!(results[0].comicvine_volume_id, 777);
        assert_eq!(results[0].rank, Some(1));
        assert_eq!(results[1].rank, None);
        assert!(results[0]
            .evidence
            .iter()
            .any(|token| token.contains("confirmed sibling issue is in this volume")));
        assert!(results[0]
            .evidence
            .iter()
            .any(|token| token.contains("publisher matches")));
        assert!(explanation.reason.is_none());
        assert!(explanation.next_steps.is_empty());
    }

    #[test]
    fn discovery_ranking_never_chooses_between_equally_plausible_volumes() {
        let issue = MatchIssue {
            issue_id: 7,
            series_name: "Mystery".to_string(),
            issue_number: "1".to_string(),
            publisher: None,
            start_year: None,
            volume_hint_ids: Vec::new(),
            aliases: Vec::new(),
            source_volume_ids: Vec::new(),
        };
        let rows = vec![
            json!({"id": 2, "name": "Mystery"}),
            json!({"id": 1, "name": "Mystery"}),
        ];
        let mut results: Vec<ComicVineSeriesResult> =
            rows.iter().filter_map(search_result).collect();
        let explanation = rank_search_results(&issue, &rows, Vec::new(), &mut results);

        assert!(explanation
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("equally plausible")));
        assert!(explanation
            .next_steps
            .iter()
            .any(|step| step.contains("never confirmed automatically")));
        assert!(explanation
            .next_steps
            .iter()
            .any(|step| step.contains("paste a ComicVine volume URL")));
        // The tie is explained, never silently collapsed to one candidate.
        assert_eq!(results[0].rank, Some(1));
        assert_eq!(results[1].rank, Some(2));
    }

    #[test]
    fn discovery_ranking_names_next_steps_when_nothing_matches() {
        let issue = MatchIssue {
            issue_id: 7,
            series_name: "Absolutely Unrelated".to_string(),
            issue_number: "1".to_string(),
            publisher: None,
            start_year: None,
            volume_hint_ids: Vec::new(),
            aliases: Vec::new(),
            source_volume_ids: Vec::new(),
        };
        let rows = vec![json!({"id": 9, "name": "Saga"})];
        let mut results: Vec<ComicVineSeriesResult> =
            rows.iter().filter_map(search_result).collect();
        let explanation = rank_search_results(&issue, &rows, Vec::new(), &mut results);

        assert_eq!(results[0].match_score, None);
        assert!(explanation
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("no ComicVine volume")));
        assert!(explanation
            .next_steps
            .iter()
            .any(|step| step.to_lowercase().contains("url")));
    }

    #[test]
    fn discovery_ranking_explains_a_single_fuzzy_partial() {
        let issue = MatchIssue {
            issue_id: 7,
            series_name: "Saga Deluxe".to_string(),
            issue_number: "1".to_string(),
            publisher: None,
            start_year: None,
            volume_hint_ids: Vec::new(),
            aliases: Vec::new(),
            source_volume_ids: Vec::new(),
        };
        let rows = vec![json!({"id": 30, "name": "Saga"})];
        let mut results: Vec<ComicVineSeriesResult> =
            rows.iter().filter_map(search_result).collect();
        let explanation = rank_search_results(&issue, &rows, Vec::new(), &mut results);

        assert_eq!(results[0].comicvine_volume_id, 30);
        assert_eq!(results[0].rank, Some(1));
        // Fuzzy title credit is partial, so the surface explains it instead of
        // presenting it as a safe exact match.
        assert!(explanation
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("partial volume candidate")));
        assert!(explanation
            .next_steps
            .iter()
            .any(|step| step.to_lowercase().contains("different name")));
    }
}
