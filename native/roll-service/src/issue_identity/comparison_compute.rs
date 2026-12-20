use super::*;

/// Ranked coverage comparison shared by the canonical v2 custom method
/// (`POST /api/v2/cblSources:compare`) and the v2 Reading List candidate
/// collection (`GET /api/v2/reading-lists/{list_id}/cblCandidates`).
pub(crate) async fn compute_source_comparison(
    pool: &deadpool_postgres::Object,
    input: &SourceComparisonInput,
    limit: i64,
) -> Result<CblSourceComparisonResponse, ApiError> {
    // Same ranking algorithm as the v2 `cblSources:compare` handler, but it
    // operates on a caller-supplied pool and id set.
    if input.distinct_ids.is_empty() {
        return Ok(CblSourceComparisonResponse {
            comicvine_issue_ids: vec![],
            input_total: 0,
            candidates_total: 0,
            candidates: vec![],
        });
    }
    let input_ids_vec = input.distinct_ids.clone();
    let coverage_rows = pool
        .run_query(
            r#"
        WITH matched AS (
            SELECT DISTINCT cse.list_id
            FROM cbl_source_entries cse
            JOIN external_identities ei ON ei.id = cse.external_issue_identity_id
            WHERE ei.provider = 'comicvine'
              AND ei.entity_type = 'issue'
              AND ei.external_id = ANY($1::text[])
        )
        SELECT csl.id, csl.name, csl.source_path, cs.repository, csl.revision_sha,
               csl.declared_issue_count,
               COUNT(cse.id)::int AS entries_total,
               COUNT(DISTINCT iei.id)::int AS distinct_source_issues
        FROM cbl_source_lists csl
        JOIN cbl_sources cs ON cs.id = csl.source_id
        JOIN cbl_source_entries cse ON cse.list_id = csl.id
        LEFT JOIN external_identities iei
               ON iei.id = cse.external_issue_identity_id
              AND iei.provider = 'comicvine' AND iei.entity_type = 'issue'
        WHERE csl.active = true
          AND csl.id IN (SELECT list_id FROM matched)
        GROUP BY csl.id, cs.id
        ORDER BY csl.name ASC, csl.id ASC
        "#,
            &[&input_ids_vec],
        )
        .await
        .map_err(|error| {
            tracing::error!(
                error_kind = crate::error_kind(&error),
                "CBL compare coverage failed"
            );
            ApiError::Internal("CBL compare failed".to_string())
        })?;

    let list_ids: Vec<i32> = coverage_rows.iter().map(|r| r.get(0)).collect();
    // One bounded set-based read of every source occurrence, in order. A null
    // identity stays in the sequence as an unresolved occurrence instead of
    // disappearing, so an incomplete source can never look exact.
    let mut rows_by_list: HashMap<i32, Vec<Option<String>>> = HashMap::new();
    if !list_ids.is_empty() {
        let source_rows = pool
            .run_query(
                r#"
            SELECT cse.list_id,
                   array_agg(ei.external_id ORDER BY cse.position ASC, cse.id ASC)
            FROM cbl_source_entries cse
            LEFT JOIN external_identities ei
                   ON ei.id = cse.external_issue_identity_id
                  AND ei.provider = 'comicvine'
                  AND ei.entity_type = 'issue'
            WHERE cse.list_id = ANY($1::int[])
            GROUP BY cse.list_id
            "#,
                &[&list_ids],
            )
            .await
            .map_err(|error| {
                tracing::error!(
                    error_kind = crate::error_kind(&error),
                    "CBL compare matches failed"
                );
                ApiError::Internal("CBL compare failed".to_string())
            })?;
        for row in source_rows {
            let occurrences: Vec<Option<String>> = row.get(1);
            rows_by_list.insert(row.get(0), occurrences);
        }
    }
    let input_id_set: HashSet<&str> = input_ids_vec.iter().map(String::as_str).collect();

    let input_total = input_ids_vec.len() as i32;
    let input_position: HashMap<&str, usize> = input_ids_vec
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();

    let mut comparisons: Vec<CblSourceComparisonMatch> = Vec::new();
    for row in &coverage_rows {
        let list_id: i32 = row.get(0);
        let list_name: String = row.get(1);
        let raw_source_path: String = row.get(2);
        let repository: String = row.get(3);
        let revision_sha: String = row.get(4);
        let declared_issue_count: Option<i32> = row.get(5);
        let entries_total: i32 = row.get(6);
        let distinct_source_issues: i32 = row.get(7);

        let source_occurrences = rows_by_list.get(&list_id).cloned().unwrap_or_default();
        let matched: Vec<String> = source_occurrences
            .iter()
            .flatten()
            .filter(|id| input_id_set.contains(id.as_str()))
            .cloned()
            .collect();
        let mut matched_seen: HashSet<String> = HashSet::new();
        let mut matched_distinct: Vec<String> = Vec::new();
        for id in &matched {
            if matched_seen.insert(id.clone()) {
                matched_distinct.push(id.clone());
            }
        }
        let matched_input_ids: Vec<String> = input_ids_vec
            .iter()
            .filter(|id| matched_seen.contains(*id))
            .cloned()
            .collect();
        let missing_input_ids: Vec<String> = input_ids_vec
            .iter()
            .filter(|id| !matched_seen.contains(*id))
            .cloned()
            .collect();
        let matched_count = matched_input_ids.len() as i32;
        let input_coverage = if input_total > 0 {
            matched_count as f64 / input_total as f64
        } else {
            0.0
        };
        let source_coverage = if distinct_source_issues > 0 {
            matched_count as f64 / distinct_source_issues as f64
        } else {
            0.0
        };
        let mut positions: Vec<usize> = Vec::new();
        for id in &matched_distinct {
            if let Some(p) = input_position.get(id.as_str()) {
                positions.push(*p);
            }
        }
        let mut pair_count = 0i32;
        let mut disagreement_count = 0i32;
        for i in 0..positions.len() {
            for j in (i + 1)..positions.len() {
                pair_count += 1;
                if positions[i] > positions[j] {
                    disagreement_count += 1;
                }
            }
        }
        let order_agreement = if pair_count == 0 {
            1.0
        } else {
            1.0 - (disagreement_count as f64 / pair_count as f64)
        };
        let score = ((55.0 * input_coverage) + (25.0 * source_coverage) + (20.0 * order_agreement))
            .round() as i32;
        let order_status = if matched_count < 2 {
            "not_comparable"
        } else if disagreement_count > 0 {
            "reordered"
        } else {
            "same_order"
        };
        let occurrences = compare_occurrences(&input.occurrences, &source_occurrences);
        let source_link_status = match input.linked_source_revisions.get(&list_id) {
            Some(linked) if linked == &revision_sha => "linked_current_revision",
            Some(_) => "linked_revision_changed",
            None => "unlinked",
        };

        comparisons.push(CblSourceComparisonMatch {
            list_id,
            list_name,
            source_path: public_cbl_source_path(&raw_source_path),
            source_repository: public_cbl_repository(&repository),
            source_ref: public_cbl_source_ref(&repository, &raw_source_path),
            revision_sha,
            declared_issue_count,
            entries_total,
            distinct_source_issues,
            matched_input_count: matched_count,
            input_total,
            matched_occurrence_count: matched.len() as i32,
            duplicate_match_count: std::cmp::max(0, matched.len() as i32 - matched_count),
            source_only_issue_count: std::cmp::max(0, distinct_source_issues - matched_count),
            input_coverage_percentage: (100.0 * input_coverage).round() as i32,
            source_coverage_percentage: (100.0 * source_coverage).round() as i32,
            order_status: order_status.to_string(),
            order_pair_count: pair_count,
            order_disagreement_count: disagreement_count,
            classification: occurrences.classification.to_string(),
            occurrence_status: occurrences.occurrence_status.to_string(),
            list_occurrence_count: input.occurrences.len() as i32,
            source_occurrence_count: source_occurrences.len() as i32,
            ordered_common_occurrence_count: occurrences.common,
            list_only_occurrence_count: occurrences.list_only,
            source_only_occurrence_count: occurrences.source_only,
            repeated_list_occurrence_count: occurrences.repeated_list,
            repeated_source_occurrence_count: occurrences.repeated_source,
            list_unresolved_occurrence_count: occurrences.unresolved_list,
            list_conflict_occurrence_count: input.conflict_occurrences,
            source_unresolved_occurrence_count: occurrences.unresolved_source,
            source_link_status: source_link_status.to_string(),
            matched_input_ids,
            missing_input_ids,
            score,
        });
    }
    comparisons.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(b.matched_input_count.cmp(&a.matched_input_count))
            .then(
                b.source_coverage_percentage
                    .cmp(&a.source_coverage_percentage),
            )
            .then(a.list_name.cmp(&b.list_name))
            .then(a.list_id.cmp(&b.list_id))
    });
    let candidates_total = comparisons.len() as i32;
    comparisons.truncate(limit as usize);
    Ok(CblSourceComparisonResponse {
        comicvine_issue_ids: input_ids_vec,
        input_total,
        candidates_total,
        candidates: comparisons,
    })
}
