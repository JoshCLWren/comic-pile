use super::*;

pub(super) async fn replay_cbl_adoption_receipt(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    list_id: i32,
    fingerprint: &str,
) -> Result<Option<CblAdoptionCommitResponseWire>, CommitErr> {
    // Rebuild the replayed response from the typed receipt rows plus the live
    // canonical list (#7648). The receipt's JSON column is still dual-written
    // but is no longer read here.
    let row = tx
        .run_query_opt(
            "SELECT r.id, r.request_fingerprint, r.custom_cbl_list_id,
                    sl.custom_cbl_list_id, sl.list_version, sl.selections_json,
                    l.name
             FROM cbl_adoption_receipts r
             LEFT JOIN custom_cbl_source_links sl
               ON sl.user_id = r.user_id
              AND sl.cbl_source_list_id = r.cbl_source_list_id
             LEFT JOIN custom_cbl_lists l
               ON l.id = sl.custom_cbl_list_id AND l.user_id = sl.user_id
             WHERE r.user_id = $1 AND r.cbl_source_list_id = $2",
            &[&user_id, &list_id],
        )
        .await
        .map_err(|e| {
            if crate::db::is_transport_failure(&e) {
                CommitErr::Db(ApiError::database_unavailable())
            } else {
                CommitErr::Unexpected(format!("lookup adoption receipt: {e}"))
            }
        })?;
    let Some(row) = row else { return Ok(None) };
    let stored_fingerprint: String = row.get(1);
    if stored_fingerprint != fingerprint {
        return Ok(None);
    }
    let receipt_id: i32 = row.get(0);
    let receipt_list_id: Option<i32> = row.get(2);
    let link_list_id: Option<i32> = row.get(3);
    // Legacy receipts predate the canonical-list column; the owner-scoped
    // source link is the durable identity for them.
    let Some(custom_cbl_list_id) = receipt_list_id.or(link_list_id) else {
        return Ok(None);
    };
    let list_version: i32 = row.get::<_, Option<i32>>(4).unwrap_or(0);
    let selections: Option<JsonValue> = row.get(5);
    // Without the live list there is no name or version to report, and a
    // receipt is deleted with its list, so this is only a torn legacy row.
    let Some(name) = row.get::<_, Option<String>>(6) else {
        return Ok(None);
    };

    let mut created_positions = Vec::new();
    let mut reused_positions = Vec::new();
    let mut unresolved_positions = Vec::new();
    let mut excluded_positions = Vec::new();
    for position in tx
        .run_query(
            "SELECT outcome, position FROM cbl_adoption_receipt_positions
             WHERE receipt_id = $1 ORDER BY outcome, ordinal",
            &[&receipt_id],
        )
        .await
        .map_err(|e| {
            if crate::db::is_transport_failure(&e) {
                CommitErr::Db(ApiError::database_unavailable())
            } else {
                CommitErr::Unexpected(format!("lookup adoption receipt positions: {e}"))
            }
        })?
    {
        let outcome: String = position.get(0);
        let value: i32 = position.get(1);
        match outcome.as_str() {
            "created" => created_positions.push(value),
            "reused" => reused_positions.push(value),
            "unresolved" => unresolved_positions.push(value),
            "excluded" => excluded_positions.push(value),
            _ => {
                return Err(CommitErr::Unexpected(format!(
                    "unknown adoption receipt position outcome: {outcome}"
                )))
            }
        }
    }

    let overlap_decisions: Vec<JsonValue> = tx
        .run_query(
            "SELECT overlap_id, choice FROM cbl_adoption_receipt_overlap_decisions
             WHERE receipt_id = $1 ORDER BY ordinal",
            &[&receipt_id],
        )
        .await
        .map_err(|e| {
            if crate::db::is_transport_failure(&e) {
                CommitErr::Db(ApiError::database_unavailable())
            } else {
                CommitErr::Unexpected(format!("lookup adoption receipt overlap decisions: {e}"))
            }
        })?
        .into_iter()
        .map(|decision| {
            serde_json::json!({
                "overlap_id": decision.get::<_, String>(0),
                "choice": decision.get::<_, String>(1),
            })
        })
        .collect();

    // #7650: a legacy receipt may predate the stored selections document. The
    // typed source-link decisions are the durable copy, so recover from them
    // instead of replaying a null document.
    let selections = match selections {
        Some(selections) => Some(selections),
        None => {
            let link = tx
                .run_query_opt(
                    concat!(
                        "SELECT ",
                        include_str!("../source_link_selections_text.sql"),
                        "
             FROM custom_cbl_source_links sl
             WHERE sl.user_id = $1 AND sl.cbl_source_list_id = $2"
                    ),
                    &[&user_id, &list_id],
                )
                .await
                .map_err(|e| {
                    if crate::db::is_transport_failure(&e) {
                        CommitErr::Db(ApiError::database_unavailable())
                    } else {
                        CommitErr::Unexpected(format!("lookup replay source link: {e}"))
                    }
                })?;
            link.and_then(|link| parse_json_text(link.get(0)))
        }
    };

    Ok(Some(CblAdoptionCommitResponseWire {
        custom_cbl_list_id,
        list_version,
        name,
        reused_positions,
        created_positions,
        excluded_positions,
        unresolved_positions,
        selections,
        overlap_decisions: Some(JsonValue::Array(overlap_decisions)),
    }))
}

fn receipt_write_error(context: &'static str) -> impl Fn(tokio_postgres::Error) -> CommitErr {
    move |e| {
        if crate::db::is_transport_failure(&e) {
            CommitErr::Db(ApiError::database_unavailable())
        } else {
            CommitErr::Unexpected(format!("{context}: {e}"))
        }
    }
}

pub(super) async fn store_cbl_adoption_receipt(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    list_id: i32,
    custom_cbl_list_id: i32,
    fingerprint: &str,
    response: &CblAdoptionCommitResponseWire,
) -> Result<(), CommitErr> {
    let response_json =
        serde_json::to_value(response).map_err(|e| CommitErr::Unexpected(e.to_string()))?;
    // Dual write (#7648): the JSON column stays the rollback copy until the
    // drop issue, and the typed rows are written from the same in-memory
    // response in the same transaction. The receipt is upserted per
    // (reader, source list), so its child rows are replaced with it.
    let receipt_id: i32 = tx
        .run_query_one(
            "INSERT INTO cbl_adoption_receipts (user_id, cbl_source_list_id, custom_cbl_list_id, request_fingerprint, created_at, response_json)
             VALUES ($1,$2,$3,$4,NOW(),$5)
             ON CONFLICT (user_id, cbl_source_list_id)
             DO UPDATE SET custom_cbl_list_id = EXCLUDED.custom_cbl_list_id, request_fingerprint = EXCLUDED.request_fingerprint, response_json = EXCLUDED.response_json, created_at = NOW()
             RETURNING id",
            &[&user_id, &list_id, &custom_cbl_list_id, &fingerprint, &response_json],
        )
        .await
        .map_err(receipt_write_error("store adoption receipt"))?
        .get(0);
    tx.run_execute(
        "DELETE FROM cbl_adoption_receipt_positions WHERE receipt_id = $1",
        &[&receipt_id],
    )
    .await
    .map_err(receipt_write_error("replace adoption receipt positions"))?;
    tx.run_execute(
        "DELETE FROM cbl_adoption_receipt_overlap_decisions WHERE receipt_id = $1",
        &[&receipt_id],
    )
    .await
    .map_err(receipt_write_error(
        "replace adoption receipt overlap decisions",
    ))?;
    tx.run_execute(
        "INSERT INTO cbl_adoption_receipt_positions (receipt_id, outcome, ordinal, position)
         SELECT $1, lists.outcome, (element.ordinality - 1)::integer,
                (element.value #>> '{}')::integer
         FROM (VALUES
             ('created', $2::jsonb -> 'created_positions'),
             ('reused', $2::jsonb -> 'reused_positions'),
             ('unresolved', $2::jsonb -> 'unresolved_positions'),
             ('excluded', $2::jsonb -> 'excluded_positions')
         ) AS lists(outcome, payload)
         CROSS JOIN LATERAL jsonb_array_elements(
             CASE WHEN jsonb_typeof(lists.payload) = 'array'
                  THEN lists.payload ELSE '[]'::jsonb END
         ) WITH ORDINALITY AS element(value, ordinality)",
        &[&receipt_id, &response_json],
    )
    .await
    .map_err(receipt_write_error("store adoption receipt positions"))?;
    tx.run_execute(
        "INSERT INTO cbl_adoption_receipt_overlap_decisions (receipt_id, ordinal, overlap_id, choice)
         SELECT $1, (element.ordinality - 1)::integer,
                element.value ->> 'overlap_id',
                element.value ->> 'choice'
         FROM jsonb_array_elements(
             CASE WHEN jsonb_typeof($2::jsonb -> 'overlap_decisions') = 'array'
                  THEN $2::jsonb -> 'overlap_decisions' ELSE '[]'::jsonb END
         ) WITH ORDINALITY AS element(value, ordinality)
         WHERE jsonb_typeof(element.value) = 'object'
           AND jsonb_typeof(element.value -> 'overlap_id') = 'string'
           AND jsonb_typeof(element.value -> 'choice') = 'string'",
        &[&receipt_id, &response_json],
    )
    .await
    .map_err(receipt_write_error("store adoption receipt overlap decisions"))?;
    Ok(())
}
