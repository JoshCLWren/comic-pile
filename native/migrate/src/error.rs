//! Error-message preservation for the refinery-backed runner.
//!
//! Refinery wraps per-migration failures as `Kind::Connection(msg, Box)`, and
//! `tokio-postgres`'s Display for a `Kind::Db` error is the literal `"db
//! error"`: the real message (constraint name, detail, hint) only exists
//! behind `as_db_error()`, which the refinery wrap discards. Walking the
//! source chain here (#6570) keeps the database's own message in the operator
//! output instead of the opaque `db error`.

/// Describe the deepest `tokio-postgres` error reachable from `error`.
pub(super) fn describe_db_error(error: &(dyn std::error::Error + 'static)) -> String {
    fn db_error_description(db: &tokio_postgres::Error) -> String {
        match db.as_db_error() {
            Some(db) => format!(
                "{}: {} (SQLSTATE {}){}",
                db.message(),
                db.detail().unwrap_or("-"),
                db.code().code(),
                db.hint()
                    .map_or_else(String::new, |hint| format!(" HINT: {hint}"))
            ),
            None => format!("database error: {db}"),
        }
    }

    fn walk(error: &(dyn std::error::Error + 'static)) -> Option<String> {
        if let Some(db) = error.downcast_ref::<tokio_postgres::Error>() {
            return Some(db_error_description(db));
        }
        let mut source = error.source();
        while let Some(current) = source {
            if let Some(db) = current.downcast_ref::<tokio_postgres::Error>() {
                return Some(db_error_description(db));
            }
            source = current.source();
        }
        None
    }

    match walk(error) {
        Some(description) => description,
        None => format!("database error: {error}"),
    }
}

/// Describe a `refinery::Error` for the operator, unwrapping the connection
/// kind so the real database message survives.
pub(super) fn describe_refinery_error(error: &refinery::Error) -> String {
    match error.kind() {
        refinery::error::Kind::Connection(msg, cause) => {
            format!(
                "migration error: {msg}: {}",
                describe_db_error(cause.as_ref())
            )
        }
        _ => format!("migration error: {error}"),
    }
}
