use super::*;

pub(super) async fn load_collection_guard_state<E: DbExec>(
    tx: &E,
    user_id: i32,
    facts: &[serde_json::Map<String, JsonValue>],
) -> Result<CollectionGuardState, ApiError> {
    let mut state = CollectionGuardState::default();
    let rows = tx.run_query(
        "SELECT id, provider, external_volume_id, thread_id, issue_id FROM collection_exclusions WHERE user_id = $1 ORDER BY id",
        &[&user_id],
    ).await.map_err(|e| tx_db_error(e, ""))?;
    for row in rows {
        let id: i32 = row.get(0);
        let provider: Option<String> = row.get(1);
        let external_volume_id: Option<String> = row.get(2);
        let thread_id: Option<i32> = row.get(3);
        let issue_id: Option<i32> = row.get(4);
        if let (Some(p), Some(ev)) = (provider, external_volume_id) {
            state.volumes.insert(normalize_volume(&p, &ev), id);
        }
        if let Some(tid) = thread_id {
            state.threads.insert(tid, id);
        }
        if let Some(iid) = issue_id {
            state.issues.insert(iid, id);
        }
    }
    if state.volumes.is_empty() && state.threads.is_empty() && state.issues.is_empty() {
        return Ok(state);
    }
    let mut identity_ids: Vec<i32> = Vec::new();
    let mut issue_ids: Vec<i32> = Vec::new();
    let mut thread_ids: Vec<i32> = Vec::new();
    for fact in facts {
        for key in ["external_series_identity_id", "external_issue_identity_id"] {
            if let Some(id) = fact.get(key).and_then(|v| v.as_i64()).map(|v| v as i32) {
                identity_ids.push(id);
            }
        }
        if let Some(id) = fact
            .get("resolved_issue_id")
            .and_then(|v| v.as_i64())
            .map(|v| v as i32)
        {
            issue_ids.push(id);
        }
        if let Some(id) = fact
            .get("thread_id")
            .and_then(|v| v.as_i64())
            .map(|v| v as i32)
        {
            thread_ids.push(id);
        }
    }
    identity_ids.sort_unstable();
    identity_ids.dedup();
    issue_ids.sort_unstable();
    issue_ids.dedup();
    thread_ids.sort_unstable();
    thread_ids.dedup();

    if !identity_ids.is_empty() {
        let rows = tx.run_query(
            "SELECT ei.id, ei.provider, ei.entity_type, ei.external_id, ve.provider, ve.external_id \
             FROM external_identities ei \
             LEFT JOIN comicvine_issues ci ON ci.external_identity_id = ei.id \
             LEFT JOIN comicvine_volumes cv ON cv.comicvine_id = ci.volume_comicvine_id \
             LEFT JOIN external_identities ve ON ve.id = cv.external_identity_id \
             WHERE ei.id = ANY($1)",
            &[&identity_ids]
        )
        .await
        .map_err(|e| tx_db_error(e, ""))?;
        for row in rows {
            let id: i32 = row.get(0);
            let provider: String = row.get(1);
            let entity_type: String = row.get(2);
            let external_id: String = row.get(3);
            let volume_provider: Option<String> = row.get(4);
            let volume_external_id: Option<String> = row.get(5);
            let mut vals: std::collections::HashSet<(String, String)> =
                std::collections::HashSet::new();
            if entity_type == "series" {
                vals.insert(normalize_volume(&provider, &external_id));
            }
            if let (Some(volume_provider), Some(volume_external_id)) =
                (volume_provider, volume_external_id)
            {
                vals.insert(normalize_volume(&volume_provider, &volume_external_id));
            }
            if !vals.is_empty() {
                state.identity_volumes.insert(id, vals);
            }
        }
        let rows = tx.run_query(
            "SELECT tesm.external_identity_id, t.id FROM thread_external_series_mappings tesm JOIN threads t ON t.id = tesm.thread_id WHERE tesm.external_identity_id = ANY($1) AND tesm.status='confirmed' AND t.user_id=$2",
            &[&identity_ids, &user_id]
        ).await.map_err(|e| tx_db_error(e, ""))?;
        for row in rows {
            state
                .series_threads
                .entry(row.get(0))
                .or_default()
                .insert(row.get(1));
        }
        let rows = tx.run_query(
            "SELECT ieim.external_identity_id, i.id FROM issue_external_identity_mappings ieim JOIN issues i ON i.id = ieim.issue_id JOIN threads t ON t.id = i.thread_id WHERE ieim.external_identity_id = ANY($1) AND ieim.status='confirmed' AND t.user_id=$2",
            &[&identity_ids, &user_id]
        ).await.map_err(|e| tx_db_error(e, ""))?;
        for row in rows {
            state
                .issue_targets
                .entry(row.get(0))
                .or_default()
                .insert(row.get(1));
        }
    }

    let mut all_issue_ids = issue_ids.clone();
    for targets in state.issue_targets.values() {
        for id in targets {
            all_issue_ids.push(*id);
        }
    }
    all_issue_ids.sort_unstable();
    all_issue_ids.dedup();
    if !all_issue_ids.is_empty() {
        let rows = tx.run_query("SELECT i.id, i.thread_id FROM issues i JOIN threads t ON t.id = i.thread_id WHERE i.id = ANY($1) AND t.user_id=$2", &[&all_issue_ids, &user_id]).await.map_err(|e| tx_db_error(e, ""))?;
        for row in rows {
            let issue_id: i32 = row.get(0);
            let tid: i32 = row.get(1);
            state.issue_threads.insert(issue_id, tid);
            thread_ids.push(tid);
        }
        let rows = tx.run_query(
            "SELECT i.id, ei.provider, ei.entity_type, ei.external_id, ve.provider, ve.external_id \
             FROM issue_external_identity_mappings ieim \
             JOIN issues i ON i.id = ieim.issue_id \
             JOIN threads t ON t.id = i.thread_id \
             JOIN external_identities ei ON ei.id = ieim.external_identity_id \
             LEFT JOIN comicvine_issues ci ON ci.external_identity_id = ei.id \
             LEFT JOIN comicvine_volumes cv ON cv.comicvine_id = ci.volume_comicvine_id \
             LEFT JOIN external_identities ve ON ve.id = cv.external_identity_id \
             WHERE i.id = ANY($1) AND t.user_id=$2 AND ieim.status='confirmed'",
            &[&all_issue_ids, &user_id]
        )
        .await
        .map_err(|e| tx_db_error(e, ""))?;
        for row in rows {
            let issue_id: i32 = row.get(0);
            let provider: String = row.get(1);
            let entity_type: String = row.get(2);
            let external_id: String = row.get(3);
            let volume_provider: Option<String> = row.get(4);
            let volume_external_id: Option<String> = row.get(5);
            let mut vals = std::collections::HashSet::new();
            if entity_type == "series" {
                vals.insert(normalize_volume(&provider, &external_id));
            }
            if let (Some(volume_provider), Some(volume_external_id)) =
                (volume_provider, volume_external_id)
            {
                vals.insert(normalize_volume(&volume_provider, &volume_external_id));
            }
            if !vals.is_empty() {
                state
                    .issue_volumes
                    .entry(issue_id)
                    .or_default()
                    .extend(vals);
            }
        }
        // Read-only catalog fallback: preserve canonical issue-level volume
        // evidence for catalog-only links until the #3221/#3231 census proves
        // no such reader rows remain. Bounded by all_issue_ids and owner-scoped.
        let rows = tx.run_query(
            "SELECT i.id, ei.provider, ei.external_id FROM issues i JOIN threads t ON t.id = i.thread_id JOIN catalog_issues ci ON ci.id = i.catalog_issue_id JOIN catalog_series cs ON cs.id = ci.catalog_series_id JOIN external_identities ei ON ei.id = cs.canonical_external_identity_id WHERE i.id = ANY($1) AND t.user_id=$2",
            &[&all_issue_ids, &user_id]
        ).await.map_err(|e| tx_db_error(e, ""))?;
        for row in rows {
            let issue_id: i32 = row.get(0);
            let provider: String = row.get(1);
            let external_id: String = row.get(2);
            state
                .issue_volumes
                .entry(issue_id)
                .or_default()
                .insert(normalize_volume(&provider, &external_id));
        }
    }

    thread_ids.sort_unstable();
    thread_ids.dedup();
    if !thread_ids.is_empty() {
        let rows = tx.run_query(
            "SELECT tesm.thread_id, ei.provider, ei.external_id FROM thread_external_series_mappings tesm JOIN external_identities ei ON ei.id = tesm.external_identity_id JOIN threads t ON t.id = tesm.thread_id WHERE tesm.thread_id = ANY($1) AND tesm.status='confirmed' AND t.user_id=$2 AND ei.entity_type='series'",
            &[&thread_ids, &user_id]
        ).await.map_err(|e| tx_db_error(e, ""))?;
        for row in rows {
            let tid: i32 = row.get(0);
            let p: String = row.get(1);
            let e: String = row.get(2);
            state
                .thread_identities
                .entry(tid)
                .or_default()
                .insert(normalize_volume(&p, &e));
        }
        // Read-only catalog fallback for catalog-only thread identities; kept
        // until the #3221/#3231 census/rehearsal proves no such rows remain.
        let rows = tx.run_query(
            "SELECT t.id, ei.provider, ei.external_id FROM threads t JOIN catalog_series cs ON cs.id = t.catalog_series_id JOIN external_identities ei ON ei.id = cs.canonical_external_identity_id WHERE t.id = ANY($1) AND t.user_id=$2",
            &[&thread_ids, &user_id]
        ).await.map_err(|e| tx_db_error(e, ""))?;
        for row in rows {
            let tid: i32 = row.get(0);
            let p: String = row.get(1);
            let e: String = row.get(2);
            state
                .thread_identities
                .entry(tid)
                .or_default()
                .insert(normalize_volume(&p, &e));
        }
    }
    Ok(state)
}

pub(super) async fn annotate_collection_exclusions<E: DbExec>(
    tx: &E,
    user_id: i32,
    facts: &mut [serde_json::Map<String, JsonValue>],
) -> Result<(), ApiError> {
    let state = load_collection_guard_state(tx, user_id, facts).await?;
    for fact in facts.iter_mut() {
        if let Some((reason, ids)) = guard_check(&state, fact) {
            fact.insert("collection_excluded".into(), JsonValue::Bool(true));
            fact.insert(
                "collection_exclusion_reason".into(),
                JsonValue::String(reason),
            );
            fact.insert(
                "collection_exclusion_ids".into(),
                JsonValue::Array(
                    ids.into_iter()
                        .map(|i| JsonValue::Number(i.into()))
                        .collect(),
                ),
            );
        } else {
            fact.insert("collection_excluded".into(), JsonValue::Bool(false));
            fact.insert("collection_exclusion_reason".into(), JsonValue::Null);
            fact.insert("collection_exclusion_ids".into(), JsonValue::Array(vec![]));
        }
    }
    Ok(())
}
