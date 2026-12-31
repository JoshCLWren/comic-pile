//! Prepare the exact collection statement and typed parameters used by the reader.

use super::{
    blocked_order_expr, build_threads_sql, cursor_clause, order_expression, Param,
    QueueBrowseFilter, QueueCursor, SetBinds, VerifiedAccessClaims,
};

/// Owner and already-evaluated sets passed to the one-statement page reader.
pub(super) struct PageOwner<'a> {
    pub claims: &'a VerifiedAccessClaims,
    pub expected_epoch: i64,
    pub preauthenticated: Option<i32>,
    pub candidates: Vec<i32>,
    pub upcoming_thread_ids: Vec<i32>,
    pub blocked_thread_ids: Vec<i32>,
    /// Bounded effective-tag selection for the active Queue (#8277). Every
    /// other collection binds the empty list as a no-op.
    pub tag_ids: Vec<i32>,
}

pub(super) fn prepare(
    owner: PageOwner<'_>,
    search: &str,
    sort: &str,
    page_size: i64,
    cursor: Option<&QueueCursor>,
    status: &str,
    browse: QueueBrowseFilter,
) -> (String, Vec<Param>) {
    // The completed and excluded collections pass no projection and an empty
    // candidate list; their ordering never uses the blocked grouping.
    let blocked = blocked_order_expr("$7");
    let order = order_expression(sort, &blocked);
    let (cursor_sql, cursor_bindings) = cursor_clause(sort, cursor);
    // The upcoming, blocked and tag selections are appended after the cursor
    // bindings, so the existing cursor placeholders keep their positions.
    // Every statement binds all three arrays; filters that do not use a set
    // apply the empty array as a no-op.
    let upcoming_param = format!("${}", 8 + cursor_bindings.len());
    let blocked_param = format!("${}", 9 + cursor_bindings.len());
    let tags_param = format!("${}", 10 + cursor_bindings.len());
    let sql = build_threads_sql(
        status,
        &order,
        &cursor_sql,
        &blocked,
        browse,
        SetBinds {
            upcoming: &upcoming_param,
            blocked: &blocked_param,
            tags: &tags_param,
        },
    );

    let mut params = vec![
        Param::Text(owner.claims.username().to_string()),
        Param::Text(owner.claims.jti().to_string()),
        Param::BigInt(owner.expected_epoch),
        Param::Text(search.to_string()),
        Param::BigInt(page_size + 1),
        Param::OptionalInt(owner.preauthenticated),
        Param::IntArray(owner.candidates),
    ];
    params.extend(cursor_bindings);
    params.push(Param::IntArray(owner.upcoming_thread_ids));
    params.push(Param::IntArray(owner.blocked_thread_ids));
    params.push(Param::IntArray(owner.tag_ids));
    (sql, params)
}
