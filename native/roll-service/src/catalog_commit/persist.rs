//! Commit persistence and concurrent-receipt replay. Split out of
//! `catalog_commit.rs` (#7428).

use super::*;

/// A concurrent identical request may have inserted the receipt after our
/// initial lookup and preview revalidation. The losing transaction must fully
/// roll back before reading the winning receipt on this connection.
#[allow(clippy::too_many_arguments)]
pub(super) async fn persist_commit_or_replay(
    conn: &mut deadpool_postgres::Object,
    user_id: i32,
    approved_rows: &[Value],
    provider: &str,
    series_external_id: &str,
    idempotency_key: &str,
    request_fingerprint: &str,
    all_rows: &[Value],
    series_metadata: Option<&Value>,
    refused_rows: &[RefusedRow],
    correlation_id: &str,
) -> Result<CommitResponse, ApiError> {
    match persist_commit_series_mapping_handler(
        conn,
        user_id,
        approved_rows,
        provider,
        series_external_id,
        idempotency_key,
        request_fingerprint,
        all_rows,
        series_metadata,
        refused_rows,
        correlation_id,
    )
    .await
    {
        Ok(response) => Ok(response),
        Err(ApiError::Conflict(code))
            if code == ERROR_IDEMPOTENCY_CONFLICT || code == ERROR_NO_APPLICABLE_ROWS =>
        {
            match replay_receipt(conn, user_id, idempotency_key, request_fingerprint).await? {
                Some(replay) => Ok(replay),
                None => Err(conflict(&code)),
            }
        }
        Err(err) => Err(err),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn persist_commit_series_mapping_handler(
    conn: &mut deadpool_postgres::Object,
    user_id: i32,
    approved_rows: &[Value],
    provider: &str,
    series_external_id: &str,
    idempotency_key: &str,
    request_fingerprint: &str,
    all_rows: &[Value],
    series_metadata: Option<&Value>,
    refused_rows: &[RefusedRow],
    correlation_id: &str,
) -> Result<CommitResponse, ApiError> {
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    let user = AuthenticatedUser::from_id(user_id);
    let issue_keys = reading_graph_guard::issue_keys(approved_rows, provider);
    let shared = SharedIssueReaders::lock(&tx, user, provider, &issue_keys).await?;
    // Re-read the approved rows' current issue identity and confirmed mapping
    // inside the transaction. Rows that changed since preview are refused
    // individually; the remaining valid approvals still persist.
    let guard = approved_row_guard::revalidate_approved_rows(
        &tx,
        user_id,
        approved_rows,
        correlation_id,
        provider,
    )
    .await?;
    approval_validation::log_refused_rows(&guard.refused);
    if guard.applicable.is_empty() {
        // Nothing applies: never return a success receipt for a fully stale
        // selection. Dropping `tx` without committing rolls every read back.
        return Err(conflict(ERROR_NO_APPLICABLE_ROWS));
    }
    let approved_rows = &guard.applicable;
    let before =
        before_overlap_volume_change(&tx, user, approved_rows, provider, series_external_id)
            .await?;
    let mut all_refused = refused_rows.to_vec();
    all_refused.extend(guard.refused);
    let refused_rows = all_refused.as_slice();
    let mut confirmed_issue_ids: Vec<i32> = Vec::new();
    let mut confirmed_identity_ids = Vec::new();
    let mut cover_outcomes: Vec<CoverOutcome> = Vec::new();
    let mut thread_ids: Vec<i32> = Vec::new();
    let mut providers = vec![provider.to_owned()];
    let mut external_ids = vec![series_external_id.to_owned()];
    for row in approved_rows {
        if let Some(value) = row.get("provider").and_then(Value::as_str) {
            providers.push(value.to_owned());
        }
        if let Some(value) = row.get("external_id").and_then(Value::as_str) {
            external_ids.push(value.to_owned());
        }
    }
    providers.sort();
    providers.dedup();
    external_ids.sort();
    external_ids.dedup();
    // metadata-json-archive-read: catalog commit pre-reads the stored archive rows under row lock to decide insert versus merge
    let existing = tx
        .query(
            "SELECT provider, entity_type, external_id, metadata_json FROM external_identities
         WHERE provider = ANY($1) AND external_id = ANY($2)
         ORDER BY provider, entity_type, external_id FOR UPDATE",
            &[&providers, &external_ids],
        )
        .await
        .map_err(db::query_error)?;
    let existing_metadata: HashMap<(String, String, String), Value> = existing
        .into_iter()
        .map(|row| ((row.get(0), row.get(1), row.get(2)), row.get(3)))
        .collect();

    let before = shared.snapshot(&tx, before).await?;
    for row in approved_rows {
        let Some(issue_id) = row
            .get("issue_id")
            .and_then(|v| v.as_i64())
            .and_then(|v| i32::try_from(v).ok())
        else {
            continue;
        };
        let row_provider = row
            .get("provider")
            .and_then(|v| v.as_str())
            .unwrap_or(provider);
        let row_eid = row
            .get("external_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let previous = existing_metadata.get(&(
            row_provider.to_owned(),
            "issue".to_owned(),
            row_eid.to_owned(),
        ));
        let metadata_known = previous.is_some();
        let issue_meta_json = fill_missing_metadata(previous, row.get("_provider_metadata"));
        let identity = tx
            .query_one(
                "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
                 VALUES ($1, 'issue', $2, $3, NOW(), NOW())
                 ON CONFLICT (provider, entity_type, external_id) DO UPDATE SET
                   metadata_json = CASE
                     WHEN $4::boolean OR COALESCE(external_identities.metadata_json::jsonb, '{}'::jsonb) = '{}'::jsonb
                       THEN EXCLUDED.metadata_json
                     ELSE external_identities.metadata_json
                   END,
                   updated_at = NOW()
                 RETURNING id, metadata_json",
                &[&row_provider, &row_eid, &issue_meta_json, &metadata_known],
            )
            .await
            .map_err(db::query_error)?;
        let identity_id: i32 = identity.get(0);
        let mut enriched: Option<Value> = None;
        if !metadata_known
            && row
                .get("_provider_metadata")
                .and_then(Value::as_object)
                .is_some()
        {
            // A concurrent insert can win after the batched read. ON CONFLICT
            // locks that row; enrich its latest metadata while the lock is held.
            let persisted: Value = identity.get(1);
            let merged = fill_missing_metadata(Some(&persisted), row.get("_provider_metadata"));
            if merged != persisted {
                tx.execute(
                    "UPDATE external_identities SET metadata_json = $2, updated_at = NOW()
                     WHERE id = $1",
                    &[&identity_id, &merged],
                )
                .await
                .map_err(db::query_error)?;
                enriched = Some(merged);
            }
        }
        tx.execute(
            "INSERT INTO issue_external_identity_mappings
             (issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
             VALUES ($1, $2, 'confirmed', $3, 1.0, NOW(), NOW())
             ON CONFLICT (issue_id, external_identity_id) DO UPDATE SET
               status='confirmed', evidence_source=$3, confidence=1.0, updated_at=NOW()",
            &[&issue_id, &identity_id, &USER_SERIES_CONFIRMATION_EVIDENCE_SOURCE],
        )
        .await
        .map_err(db::query_error)?;
        // Derive the cover outcome from the metadata actually persisted, so a
        // provider that returned nothing is reported as unresolved rather
        // than as a successful hydration.
        record_cover_outcome(
            &mut cover_outcomes,
            row,
            previous,
            identity.get(1),
            enriched,
        );
        confirmed_issue_ids.push(issue_id);
        confirmed_identity_ids.push(identity_id);
        if let Some(tid) = row
            .get("thread_id")
            .and_then(|v| v.as_i64())
            .and_then(|v| i32::try_from(v).ok())
        {
            thread_ids.push(tid);
        }
    }

    // series identity + thread links
    let previous_series = existing_metadata.get(&(
        provider.to_owned(),
        "series".to_owned(),
        series_external_id.to_owned(),
    ));
    let series_metadata_known = previous_series.is_some();
    let series_meta_json = fill_missing_metadata(previous_series, series_metadata);
    let series_identity = tx
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ($1, 'series', $2, $3, NOW(), NOW())
             ON CONFLICT (provider, entity_type, external_id) DO UPDATE SET
               metadata_json = CASE
                 WHEN $4::boolean OR COALESCE(external_identities.metadata_json::jsonb, '{}'::jsonb) = '{}'::jsonb
                   THEN EXCLUDED.metadata_json
                 ELSE external_identities.metadata_json
               END,
               updated_at = NOW()
             RETURNING id, metadata_json",
            &[&provider, &series_external_id, &series_meta_json, &series_metadata_known],
        )
        .await
        .map_err(db::query_error)?;
    let series_identity_id: i32 = series_identity.get(0);
    if !series_metadata_known && series_metadata.and_then(Value::as_object).is_some() {
        let persisted: Value = series_identity.get(1);
        let enriched = fill_missing_metadata(Some(&persisted), series_metadata);
        if enriched != persisted {
            tx.execute(
                "UPDATE external_identities SET metadata_json = $2, updated_at = NOW()
                 WHERE id = $1",
                &[&series_identity_id, &enriched],
            )
            .await
            .map_err(db::query_error)?;
        }
    }
    crate::issue_identity::ensure_catalog_rows_for_confirmed_mappings(
        &tx,
        series_identity_id,
        &confirmed_issue_ids,
        &confirmed_identity_ids,
    )
    .await?;

    confirmed_links::persist(
        &tx,
        user_id,
        provider,
        series_identity_id,
        &thread_ids,
        &confirmed_issue_ids,
        &confirmed_identity_ids,
    )
    .await?;

    let already_confirmed: Vec<i32> = all_rows
        .iter()
        .filter(|r| {
            r.get("classification").and_then(|v| v.as_str()) == Some("already_confirmed")
                && r.get("issue_id").and_then(|v| v.as_i64()).is_some()
                && r.get("thread_id").and_then(|v| v.as_i64()).is_some()
        })
        .filter_map(|r| {
            r.get("issue_id")
                .and_then(|v| v.as_i64())
                .and_then(|v| i32::try_from(v).ok())
        })
        .collect();
    let needs_review: Vec<i32> = all_rows
        .iter()
        .filter(|r| {
            let c = r
                .get("classification")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            LEFTOVER_CLASSIFICATIONS.contains(&c)
                && r.get("issue_id").and_then(|v| v.as_i64()).is_some()
                && r.get("thread_id").and_then(|v| v.as_i64()).is_some()
        })
        .filter_map(|r| {
            r.get("issue_id")
                .and_then(|v| v.as_i64())
                .and_then(|v| i32::try_from(v).ok())
        })
        .collect();

    shared.validate(&tx, before).await?;

    let response = CommitResponse {
        idempotency_key: idempotency_key.to_string(),
        confirmed_issue_ids: confirmed_issue_ids.clone(),
        already_confirmed_issue_ids: already_confirmed,
        needs_review_issue_ids: needs_review,
        hydration_queued_issue_ids: hydration_queued_issue_ids(approved_rows),
        series_mapping: CommitSeriesMapping {
            provider: provider.to_string(),
            external_id: series_external_id.to_string(),
            status: "confirmed".to_string(),
            evidence_source: USER_SERIES_CONFIRMATION_EVIDENCE_SOURCE.to_string(),
        },
        refused_rows: refused_rows.to_vec(),
        cover_outcomes,
    };
    let response_json = serde_json::to_value(&response)
        .map_err(|_| ApiError::Internal("serialization failed".to_string()))?;

    let receipt = match tx
        .query_one(
            "INSERT INTO catalog_commit_receipts
             (user_id, idempotency_key, endpoint, request_fingerprint, created_at, updated_at)
             VALUES ($1, $2, $3, $4, NOW(), NOW())
             RETURNING id",
            &[
                &user_id,
                &idempotency_key,
                &COMMIT_ENDPOINT,
                &request_fingerprint,
            ],
        )
        .await
    {
        Ok(receipt) => receipt,
        Err(err) => {
            if err.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION) {
                // PostgreSQL has aborted this transaction. Explicitly roll it
                // back before the caller can safely query the winning receipt.
                tx.rollback().await.map_err(db::query_error)?;
                return Err(conflict(ERROR_IDEMPOTENCY_CONFLICT));
            }
            return Err(db::query_error(err));
        }
    };
    let receipt_id: i32 = receipt.get(0);
    persist_receipt_rows(&tx, receipt_id, series_identity_id, &response_json).await?;

    tx.commit().await.map_err(db::query_error)?;
    Ok(response)
}

/// Write the typed receipt rows from the same in-memory response in the same
/// transaction (#7648). The legacy JSON column is retired (#7661) and no longer
/// written; a later contract migration drops it.
async fn persist_receipt_rows(
    tx: &deadpool_postgres::Transaction<'_>,
    receipt_id: i32,
    series_identity_id: i32,
    response: &Value,
) -> Result<(), ApiError> {
    tx.execute(
        "INSERT INTO catalog_commit_receipt_series
             (receipt_id, external_identity_id, status, evidence_source)
         SELECT $1, $2,
                $3::json -> 'series_mapping' ->> 'status',
                $3::json -> 'series_mapping' ->> 'evidence_source'
         WHERE $3::json -> 'series_mapping' IS NOT NULL",
        &[&receipt_id, &series_identity_id, response],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "INSERT INTO catalog_commit_receipt_issues (receipt_id, outcome, position, issue_id)
         SELECT $1, lists.outcome, (element.ordinality - 1)::integer,
                (element.value #>> '{}')::integer
         FROM (VALUES
             ('confirmed', $2::json -> 'confirmed_issue_ids'),
             ('already_confirmed', $2::json -> 'already_confirmed_issue_ids'),
             ('needs_review', $2::json -> 'needs_review_issue_ids'),
             ('hydration_queued', $2::json -> 'hydration_queued_issue_ids')
         ) AS lists(outcome, payload)
         CROSS JOIN LATERAL json_array_elements(
             CASE WHEN json_typeof(lists.payload) = 'array'
                  THEN lists.payload ELSE '[]'::json END
         ) WITH ORDINALITY AS element(value, ordinality)",
        &[&receipt_id, response],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "INSERT INTO catalog_commit_receipt_covers
             (receipt_id, position, row_id, issue_id, thread_id, status, reason_code)
         SELECT $1, (element.ordinality - 1)::integer,
                element.value ->> 'row_id',
                (element.value ->> 'issue_id')::integer,
                (element.value ->> 'thread_id')::integer,
                element.value ->> 'status',
                element.value ->> 'reason_code'
         FROM json_array_elements(
             CASE WHEN json_typeof($2::json -> 'cover_outcomes') = 'array'
                  THEN $2::json -> 'cover_outcomes' ELSE '[]'::json END
         ) WITH ORDINALITY AS element(value, ordinality)",
        &[&receipt_id, response],
    )
    .await
    .map_err(db::query_error)?;
    // A refused row is diagnostic: its issue/thread id came from the request
    // and may no longer exist, so the FK columns keep only ids that do.
    tx.execute(
        "INSERT INTO catalog_commit_receipt_refused_rows
             (receipt_id, position, row_id, issue_id, thread_id, reason_code, correlation_id)
         SELECT $1, (element.ordinality - 1)::integer,
                element.value ->> 'row_id',
                i.id, t.id,
                element.value ->> 'reason_code',
                element.value ->> 'correlation_id'
         FROM json_array_elements(
             CASE WHEN json_typeof($2::json -> 'refused_rows') = 'array'
                  THEN $2::json -> 'refused_rows' ELSE '[]'::json END
         ) WITH ORDINALITY AS element(value, ordinality)
         LEFT JOIN public.issues i
           ON i.id = (element.value ->> 'issue_id')::integer
         LEFT JOIN public.threads t
           ON t.id = (element.value ->> 'thread_id')::integer",
        &[&receipt_id, response],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}
