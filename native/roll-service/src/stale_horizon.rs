//! Stale-horizon contract shared by the retained v1 read and the v2
//! `collection=stale` filtered read.

/// Default stale horizon shared by both stale read surfaces.
pub const DEFAULT_STALE_DAYS: i64 = 30;
/// Upper bound for a stale horizon before it narrows to the `int4` SQL bind.
pub const MAX_STALE_DAYS: i64 = 3650;

/// Validate and narrow a stale horizon for both stale read surfaces.
///
/// Bounding before the `int4` conversion keeps a hostile `days` value from
/// wrapping into a zero or negative interval. The v1 read and the v2
/// `collection=stale` collection must agree on this contract.
pub fn validate_stale_days(days: i64) -> Result<i32, crate::ApiError> {
    if !(1..=MAX_STALE_DAYS).contains(&days) {
        return Err(crate::ApiError::Unprocessable(format!(
            "days must be between 1 and {MAX_STALE_DAYS}"
        )));
    }
    i32::try_from(days).map_err(|_| {
        crate::ApiError::Unprocessable(format!("days must be between 1 and {MAX_STALE_DAYS}"))
    })
}

/// Resolve an optional query horizon against the shared default and bounds.
pub fn stale_days_from_query(days: Option<i64>) -> Result<i32, crate::ApiError> {
    validate_stale_days(days.unwrap_or(DEFAULT_STALE_DAYS))
}
