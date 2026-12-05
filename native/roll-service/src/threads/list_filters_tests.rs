//! Focused regression tests for the documented filtered thread collections (#5971).
//!
//! Covers the collection selector/alias behaviour, the stale keyset ordering and
//! the published OpenAPI contract of the standard filtered thread list read.

use super::list_filters::{parse_collection, resolve_sort, stale_sql, ThreadCollection};
use super::blocked_order_expr;
use serde_json::Value;

fn document() -> Value {
    serde_json::to_value(crate::openapi::canonical_openapi()).expect("canonical OpenAPI document")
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
fn filtered_collection_selector_validates_and_accepts_aliases() {
    assert_eq!(
        parse_collection(None, None).unwrap(),
        ThreadCollection::Active
    );
    assert_eq!(
        parse_collection(Some("stale"), None).unwrap(),
        ThreadCollection::Stale
    );
    assert_eq!(
        parse_collection(None, Some("excluded")).unwrap(),
        ThreadCollection::Excluded
    );
    assert!(
        parse_collection(Some("active"), Some("completed")).is_err(),
        "disagreeing aliases must be rejected"
    );
    assert!(parse_collection(Some("bogus"), None).is_err());

    assert_eq!(resolve_sort(None, None, "position").unwrap(), "position");
    assert_eq!(
        resolve_sort(None, Some("title"), "position").unwrap(),
        "title"
    );
    assert!(
        resolve_sort(Some("title"), Some("created"), "position").is_err(),
        "disagreeing sort aliases must be rejected"
    );
    assert!(resolve_sort(Some("bogus"), None, "position").is_err());
}

#[test]
fn stale_collection_keeps_its_own_order_and_membership() {
    let blocked = blocked_order_expr("$7");
    let sql = stale_sql("", &blocked);
    let ranked = cte_body(&sql, "ranked");
    let page = cte_body(&sql, "page");
    assert!(ranked.contains("AND t.queue_position >= 1"));
    assert!(
        page.contains("t.last_activity_at ASC NULLS FIRST, t.id"),
        "stale rows order by last activity: {page}"
    );
    assert!(
        !page.contains("t.queue_position >= 1"),
        "stale includes active threads that hold no queue slot: {page}"
    );
    assert!(sql.contains("t.id = ANY($7::int[])"));
    assert!(sql.contains("make_interval(days => $8::int)"));
    assert!(sql.contains("COALESCE(p.display_position, p.queue_position)"));
    for placeholder in [
        "{status}",
        "{ranked_membership}",
        "{page_membership}",
        "{queue_position_expr}",
        "{page_predicate}",
        "{active_count_where}",
        "{filtered_count_where}",
    ] {
        assert!(
            !sql.contains(placeholder),
            "unexpanded SQL placeholder {placeholder}"
        );
    }
}

/// #5971: the standard collection read publishes the documented filtered
/// collections, the `order_by` alias of `sort`, and the stale horizon.
#[test]
fn thread_list_documents_filtered_reads() {
    use super::ThreadsApi;
    use utoipa::OpenApi;

    let doc = document();
    let parameters = doc["paths"]["/api/v2/threads"]["get"]["parameters"]
        .as_array()
        .expect("thread list parameters");
    let names: Vec<&str> = parameters
        .iter()
        .filter_map(|parameter| parameter["name"].as_str())
        .collect();
    for expected in [
        "collection",
        "filter",
        "order_by",
        "days",
        "page_size",
        "page_token",
        "search",
        "sort",
    ] {
        assert!(
            names.contains(&expected),
            "thread list is missing the {expected} parameter: {names:?}"
        );
    }
    assert!(
        doc["paths"]["/api/v2/threads"]["get"]["description"]
            .as_str()
            .is_some_and(|description| description.contains("stale")),
        "the collection read must document the stale collection"
    );
}
