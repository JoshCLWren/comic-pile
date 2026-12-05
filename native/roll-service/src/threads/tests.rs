
use super::*;
use serde_json::json;

#[test]
fn thread_detail_contract_keeps_legacy_fields_and_defaults() {
    let detail = ThreadDetailResponse {
        id: 7,
        title: "Saga".to_string(),
        issues_remaining: 3,
        queue_position: 1,
        status: "active".to_string(),
        last_rating: None,
        last_activity_at: None,
        notes: None,
        is_test: false,
        is_blocked: false,
        blocking_reasons: Vec::new(),
        created_at: "2026-01-01 00:00:00.000000".to_string(),
        total_issues: Some(3),
        reading_progress: None,
        next_unread_issue_id: Some(9),
        next_unread_issue_number: Some("1".to_string()),
        manual_creator_credits: json!([]),
    };
    let value = serde_json::to_value(detail).expect("detail is serializable");
    for field in [
        "id",
        "title",
        "issues_remaining",
        "queue_position",
        "status",
        "last_rating",
        "last_activity_at",
        "notes",
        "is_test",
        "is_blocked",
        "blocking_reasons",
        "created_at",
        "total_issues",
        "reading_progress",
        "next_unread_issue_id",
        "next_unread_issue_number",
        "manual_creator_credits",
    ] {
        assert!(value.get(field).is_some(), "missing legacy field {field}");
    }
    assert!(
        value.get("format").is_none(),
        "retired format field must not be serialized"
    );
}

#[test]
fn cursor_round_trip_binds_search_and_sort() {
    let cursor = QueueCursor {
        sort: "position".to_string(),
        search: "saga".to_string(),
        values: vec!["0".into(), "4".into(), "7".into()],
    };
    let token = encode_cursor(&cursor);
    assert_eq!(
        decode_cursor(&token, "position", "saga").expect("valid cursor"),
        cursor
    );
    assert_eq!(
        decode_cursor(&token, "title", "saga").unwrap_err().detail(),
        "Queue page token does not match current search or sort"
    );
}

#[test]
fn cursor_rejects_malformed_values() {
    let token =
        URL_SAFE_NO_PAD.encode(br#"{"search":"","sort":"position","values":["2","1","2"]}"#);
    assert_eq!(
        decode_cursor(&token, "position", "").unwrap_err().detail(),
        "Invalid Queue page token values"
    );
    assert_eq!(
        decode_cursor("not-base64", "position", "")
            .unwrap_err()
            .detail(),
        "Invalid Queue page token"
    );
}

#[test]
fn series_metadata_uses_only_confirmed_values() {
    let documents = vec![json!({
        "start_year": "1995",
        "volume": {"name": "Uncanny X-Men"},
        "publisher": {"name": "Marvel"}
    })];
    let metadata = series_metadata(&documents, "X-Men").expect("metadata");
    assert_eq!(metadata.year, Some(1995));
    assert_eq!(metadata.volume.as_deref(), Some("Uncanny X-Men"));
    assert_eq!(metadata.publisher.as_deref(), Some("Marvel"));
    assert!(series_metadata(&[], "X-Men").is_none());
    // A confirmed volume that repeats the title is still real metadata.
    // Suppressing it made the Queue claim the volume was unknown (#5487).
    assert_eq!(
        series_metadata(&documents, "Uncanny X-Men")
            .expect("metadata")
            .volume
            .as_deref(),
        Some("Uncanny X-Men")
    );
}

#[test]
fn run_label_prefers_a_specific_label_but_keeps_a_title_match() {
    let metadata = json!({
        "volume": {"name": "Superman"},
        "volume_name": "Superman (2023)",
        "name": "Superman"
    });
    let map = metadata.as_object().expect("object");
    // A more specific confirmed alias still wins over the title match.
    assert_eq!(
        run_label(map, "Superman").as_deref(),
        Some("Superman (2023)")
    );

    let only_title = json!({"volume": {"name": "Superman"}});
    let map = only_title.as_object().expect("object");
    assert_eq!(run_label(map, "superman").as_deref(), Some("Superman"));

    let whitespace = json!({"volume_name": "  Batman   Vol. 1  "});
    let map = whitespace.as_object().expect("object");
    assert_eq!(run_label(map, "Batman").as_deref(), Some("Batman Vol. 1"));

    let empty = json!({"volume": {"name": "   "}});
    assert!(run_label(empty.as_object().expect("object"), "Batman").is_none());
}

#[test]
fn threads_openapi_documents_the_collection_read() {
    use utoipa::OpenApi;
    let document = serde_json::to_value(ThreadsApi::openapi()).expect("threads OpenAPI");
    let operation = &document["paths"]["/api/v2/threads"]["get"];
    assert_eq!(operation["operationId"], "list_threads_documentation");
    let response = &operation["responses"]["200"]["content"]["application/json"]["schema"];
    assert_eq!(response["$ref"], "#/components/schemas/ThreadListResponse");
}

#[test]
fn threads_openapi_documents_the_v2_standard_create() {
    use utoipa::OpenApi;
    let document = serde_json::to_value(ThreadsApi::openapi()).expect("threads OpenAPI");
    let operation = &document["paths"]["/api/v2/threads"]["post"];
    assert_eq!(operation["operationId"], "create_thread_v2_documentation");
    assert_eq!(
        operation["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/ThreadCreateRequest"
    );
    assert_eq!(
        operation["responses"]["201"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/ThreadResponse"
    );
    assert!(
        operation["description"]
            .as_str()
            .is_some_and(|description| description.contains("Location")),
        "the 201 Location/name contract must be documented"
    );
    assert!(document["components"]["schemas"]["ThreadCreateRequest"].is_object());
    assert!(document["components"]["schemas"]["ThreadResponse"].is_object());
}

#[test]
fn threads_openapi_documents_the_completed_collection_read() {
    use utoipa::OpenApi;
    let document = serde_json::to_value(ThreadsApi::openapi()).expect("threads OpenAPI");
    let operation = &document["paths"]["/api/v1/threads/completed/threads"]["get"];
    assert_eq!(
        operation["operationId"],
        "list_completed_threads_documentation"
    );
    assert_eq!(
        operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/ThreadListResponse"
    );
}

#[test]
fn completed_position_sort_uses_created_cursor_order() {
    let requested_sort = "position";
    let effective_sort = if requested_sort == "position" {
        "created"
    } else {
        requested_sort
    };
    assert_eq!(effective_sort, "created");
    assert_eq!(cursor_clause(effective_sort, None).0, "");
}

/// Slice one named CTE body out of the assembled statement.
fn cte_body<'a>(sql: &'a str, name: &str) -> &'a str {
    let after = sql
        .split_once(&format!("{name} AS ("))
        .unwrap_or_else(|| panic!("missing {name} CTE"))
        .1;
    after.split("\n),").next().expect("CTE terminator")
}

#[test]
fn active_queue_rows_ranks_and_totals_share_one_membership_predicate() {
    let blocked = blocked_order_expr("$7");
    let order = order_expression("position", &blocked);
    let sql = build_threads_sql("active", &order, "", &blocked);

    let ranked = cte_body(&sql, "ranked");
    let page = cte_body(&sql, "page");
    assert!(
        ranked.contains("AND t.queue_position >= 1"),
        "ranked rows must be queue members: {ranked}"
    );
    assert!(
        page.contains("AND t.queue_position >= 1"),
        "rendered rows must be queue members: {page}"
    );
    assert!(
        sql.contains("WHERE t.status = 'active' AND t.queue_position >= 1"),
        "totals must count exactly the rows the list renders"
    );
    for placeholder in [
        "{queue_membership}",
        "{order}",
        "{cursor}",
        "{blocked}",
        "{activity_timestamp}",
        "{created_timestamp}",
        "{tag_created_timestamp}",
        "{tag_updated_timestamp}",
    ] {
        assert!(
            !sql.contains(placeholder),
            "unexpanded SQL placeholder {placeholder}"
        );
    }
}

#[test]
fn non_queue_collections_keep_their_own_membership() {
    let blocked = blocked_order_expr("$7");
    let order = order_expression("created", &blocked);
    for status in ["completed", "excluded"] {
        let sql = build_threads_sql(status, &order, "", &blocked);
        let ranked = cte_body(&sql, "ranked");
        let page = cte_body(&sql, "page");
        assert!(
            !ranked.contains("t.queue_position >= 1"),
            "{status} rows are not queue members: {ranked}"
        );
        assert!(
            !page.contains("t.queue_position >= 1"),
            "{status} rows are not queue members: {page}"
        );
        assert!(
            sql.contains("WHERE FALSE"),
            "{status} totals must stay retired, not count queue slots"
        );
    }
}

#[test]
fn every_thread_sort_ends_in_a_unique_id_tie_breaker() {
    let blocked = blocked_order_expr("$7");
    assert_eq!(
        order_expression("position", &blocked),
        format!("({blocked}), t.queue_position, t.id")
    );
    assert_eq!(order_expression("title", &blocked), "t.title, t.id");
    assert_eq!(
        order_expression("created", &blocked),
        "t.created_at DESC, t.id DESC"
    );
    for sort in ["position", "title", "created"] {
        let order = order_expression(sort, &blocked);
        assert!(
            order.contains("t.id"),
            "{sort} order must break ties by the unique thread id: {order}"
        );
    }
}

#[test]
fn cursor_predicates_follow_the_same_total_sort_keys() {
    let (position_sql, _) = cursor_clause(
        "position",
        Some(&QueueCursor {
            sort: "position".to_string(),
            search: String::new(),
            values: vec!["0".into(), "4".into(), "7".into()],
        }),
    );
    assert!(
        position_sql.contains("(t.queue_position, t.id) > ($10::int, $11::int)"),
        "position cursor must continue after the full (position, id) key"
    );
    assert!(
        position_sql.contains("{blocked}"),
        "position cursor must respect blocked grouping"
    );

    let (title_sql, _) = cursor_clause(
        "title",
        Some(&QueueCursor {
            sort: "title".to_string(),
            search: String::new(),
            values: vec!["Saga".into(), "7".into()],
        }),
    );
    assert!(title_sql.contains("(t.title, t.id) > ($9::text, $10::int)"));

    let (created_sql, _) = cursor_clause(
        "created",
        Some(&QueueCursor {
            sort: "created".to_string(),
            search: String::new(),
            values: vec!["2026-01-01T00:00:00+00:00".into(), "7".into()],
        }),
    );
    assert!(created_sql.contains("t.created_at = ($9::text)::timestamptz AND t.id < $10::int"));
}

#[test]
fn thread_page_position_uses_the_same_queue_membership() {
    let expression = display_position_expr("1", "t.id", "$1");
    assert!(
        expression.contains("AND t.queue_position >= 1"),
        "thread-page rank must match the Queue list's membership: {expression}"
    );
    assert!(
        expression.contains("ORDER BY (NOT (t.id = ANY($1::int[]))), t.queue_position, t.id"),
        "thread-page rank must use the Queue list's total order: {expression}"
    );
}
