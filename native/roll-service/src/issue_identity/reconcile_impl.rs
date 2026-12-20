use super::*;

pub(super) async fn reconcile_entries_impl<E: DbExec>(
    tx: &E,
    user_id: i32,
    list_meta: &CblListMeta,
    positions: Option<&[i32]>,
) -> Result<Vec<serde_json::Map<String, JsonValue>>, ApiError> {
    let rows = match positions {
        Some(positions) => tx
            .run_query(
                r#"
        SELECT cse.id, cse.position, cse.series_name, cse.issue_number,
               ei.external_id AS comicvine_issue_id,
               cse.external_issue_identity_id, cse.external_series_identity_id,
               ev.provider AS series_provider, ev.external_id AS series_external_id,
               cse.volume_year, cse.publication_year
        FROM cbl_source_entries cse
        LEFT JOIN external_identities ei ON ei.id = cse.external_issue_identity_id
        LEFT JOIN external_identities ev ON ev.id = cse.external_series_identity_id
        WHERE cse.list_id = $1 AND cse.position = ANY($2::int[])
        ORDER BY cse.position ASC, cse.id ASC
        "#,
                &[&list_meta.id, &positions],
            )
            .await
            .map_err(|e| tx_db_error(e, ""))?,
        None => tx
            .run_query(
                r#"
        SELECT cse.id, cse.position, cse.series_name, cse.issue_number,
               ei.external_id AS comicvine_issue_id,
               cse.external_issue_identity_id, cse.external_series_identity_id,
               ev.provider AS series_provider, ev.external_id AS series_external_id,
               cse.volume_year, cse.publication_year
        FROM cbl_source_entries cse
        LEFT JOIN external_identities ei ON ei.id = cse.external_issue_identity_id
        LEFT JOIN external_identities ev ON ev.id = cse.external_series_identity_id
        WHERE cse.list_id = $1
        ORDER BY cse.position ASC, cse.id ASC
        "#,
                &[&list_meta.id],
            )
            .await
            .map_err(|e| tx_db_error(e, ""))?,
    };
    // Normalize the exact requested tuples once. Do not form the Cartesian
    // product of independent title/number or volume/number sets.
    let mut title_keys = Vec::new();
    let mut volume_keys = Vec::new();
    let mut cvids = Vec::new();
    for row in &rows {
        let series_name: String = row.get(2);
        let issue_number: String = row.get(3);
        let Some(cvid) = row.get::<_, Option<String>>(4) else {
            continue;
        };
        let cvid = cvid.trim();
        if cvid.is_empty() {
            continue;
        }
        cvids.push(cvid.to_string());
        let title = normalize_series_title_for_match(&series_name);
        let number = normalize_title_number(&issue_number);
        if number.is_empty() {
            continue;
        }
        if !title.is_empty() {
            title_keys.push((title, number.clone()));
        }
        if row
            .get::<_, Option<String>>(7)
            .as_deref()
            .is_some_and(|p| p.eq_ignore_ascii_case("comicvine"))
        {
            if let Some(volume) = row.get::<_, Option<String>>(8) {
                let volume = volume.trim();
                if !volume.is_empty() {
                    volume_keys.push((volume.to_string(), number));
                }
            }
        }
    }
    sort_dedup(&mut title_keys);
    sort_dedup(&mut volume_keys);
    sort_dedup(&mut cvids);
    let fallback_index =
        load_owned_issue_fallback_index(tx, user_id, &title_keys, &volume_keys).await?;
    // Only rows that actually passed Rust's matching need issue/series
    // mapping guards. Do not reload every issue in a confirmed volume.
    let mut candidate_issue_ids: Vec<_> = fallback_index.rows.iter().map(|row| row.id).collect();
    let mut candidate_thread_ids: Vec<_> = fallback_index
        .rows
        .iter()
        .map(|row| row.thread_id)
        .collect();
    sort_dedup(&mut candidate_issue_ids);
    sort_dedup(&mut candidate_thread_ids);

    let identity_index = load_adoption_identity_index(
        tx,
        user_id,
        &cvids,
        &candidate_issue_ids,
        &candidate_thread_ids,
    )
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        let cse_id: i32 = row.get(0);
        let position: i32 = row.get(1);
        let series_name: String = row.get(2);
        let issue_number: String = row.get(3);
        let comicvine_issue_id: Option<String> = row.get(4);
        let external_issue_identity_id: Option<i32> = row.get(5);
        let external_series_identity_id: Option<i32> = row.get(6);
        let series_provider: Option<String> = row.get(7);
        let series_external_id: Option<String> = row.get(8);
        let volume_year: Option<i32> = row.get(9);
        let publication_year: Option<i32> = row.get(10);
        // Only a ComicVine series identity may verify a title/number fallback.
        let series_external_id_for_resolution = if series_provider
            .as_deref()
            .map(|p| p.eq_ignore_ascii_case("comicvine"))
            .unwrap_or(false)
        {
            series_external_id.as_deref()
        } else {
            None
        };
        let (
            resolved_issue_id,
            canonical_issue_id,
            resolution_status,
            is_duplicate_identity,
            read_status,
            read_at,
        ) = resolve_canonical_for_entry_batched(
            comicvine_issue_id.as_deref(),
            &series_name,
            &issue_number,
            series_external_id_for_resolution,
            &fallback_index,
            &identity_index,
        );
        let mut entry = serde_json::Map::new();
        entry.insert("cbl_position".into(), JsonValue::Number(position.into()));
        entry.insert("cbl_entry_id".into(), JsonValue::Number(cse_id.into()));
        entry.insert("series_name".into(), JsonValue::String(series_name));
        entry.insert("issue_number".into(), JsonValue::String(issue_number));
        entry.insert(
            "comicvine_issue_id".into(),
            comicvine_issue_id
                .map(JsonValue::String)
                .unwrap_or(JsonValue::Null),
        );
        let comicvine_series_id = if series_provider
            .as_deref()
            .map(|s| s.eq_ignore_ascii_case("comicvine"))
            .unwrap_or(false)
        {
            series_external_id.clone()
        } else {
            None
        };
        entry.insert(
            "comicvine_series_id".into(),
            comicvine_series_id
                .map(JsonValue::String)
                .unwrap_or(JsonValue::Null),
        );
        entry.insert(
            "series_provider".into(),
            series_provider
                .map(JsonValue::String)
                .unwrap_or(JsonValue::Null),
        );
        entry.insert(
            "series_external_id".into(),
            series_external_id
                .map(JsonValue::String)
                .unwrap_or(JsonValue::Null),
        );
        entry.insert(
            "external_issue_identity_id".into(),
            external_issue_identity_id
                .map(|v| JsonValue::Number(v.into()))
                .unwrap_or(JsonValue::Null),
        );
        entry.insert(
            "external_series_identity_id".into(),
            external_series_identity_id
                .map(|v| JsonValue::Number(v.into()))
                .unwrap_or(JsonValue::Null),
        );
        entry.insert(
            "volume_year".into(),
            volume_year
                .map(|v| JsonValue::Number(v.into()))
                .unwrap_or(JsonValue::Null),
        );
        entry.insert(
            "publication_year".into(),
            publication_year
                .map(|v| JsonValue::Number(v.into()))
                .unwrap_or(JsonValue::Null),
        );
        entry.insert(
            "resolved_issue_id".into(),
            resolved_issue_id
                .map(|v| JsonValue::Number(v.into()))
                .unwrap_or(JsonValue::Null),
        );
        entry.insert(
            "canonical_issue_id".into(),
            canonical_issue_id
                .map(|v| JsonValue::Number(v.into()))
                .unwrap_or(JsonValue::Null),
        );
        entry.insert(
            "resolution_status".into(),
            JsonValue::String(resolution_status),
        );
        entry.insert(
            "is_duplicate_identity".into(),
            JsonValue::Bool(is_duplicate_identity),
        );
        entry.insert(
            "read_status".into(),
            read_status
                .map(JsonValue::String)
                .unwrap_or(JsonValue::Null),
        );
        entry.insert(
            "read_at".into(),
            read_at.map(JsonValue::String).unwrap_or(JsonValue::Null),
        );
        entry.insert(
            "series_group_id".into(),
            JsonValue::String(cbl_series_group_id(&entry)),
        );
        out.push(entry);
    }
    annotate_collection_exclusions(tx, user_id, &mut out).await?;
    Ok(out)
}

pub(super) fn sort_dedup<T: Ord + Clone>(values: &mut Vec<T>) {
    values.sort_unstable();
    values.dedup();
}
