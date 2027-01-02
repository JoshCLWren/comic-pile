//! User resolution, key parsing and validation, and rounding statistics.

use super::*;

pub(super) async fn resolve_user_id(state: &AppState, claims: &VerifiedAccessClaims) -> Result<i32, ApiError> {
    let username = claims.username().to_string();
    let jti = claims.jti().to_string();
    let expected_epoch = claims.expected_epoch().unwrap_or(i64::MAX);
    let connection = checkout(state).await?;
    let row = crate::db::query_one_optional(
        state,
        connection,
        "WITH auth AS (
            SELECT u.id AS user_id,
                   COALESCE(trunc(extract(epoch FROM u.password_changed_at))::bigint, 0) AS password_epoch,
                   EXISTS(SELECT 1 FROM revoked_tokens r WHERE r.jti = $2) AS revoked
            FROM users u WHERE u.username = $1 LIMIT 1
         )
         SELECT user_id, password_epoch, revoked FROM auth",
        &[&username, &jti],
    )
    .await?;
    let row = row.ok_or_else(|| ApiError::Unauthorized("User not found".to_string()))?;
    let user_id: i32 = row.get(0);
    let epoch: i64 = row.get(1);
    let revoked: bool = row.get(2);
    if revoked {
        return Err(ApiError::Unauthorized("Token has been revoked".to_string()));
    }
    if expected_epoch < epoch {
        return Err(ApiError::Unauthorized(
            "Password changed; please sign in again.".to_string(),
        ));
    }
    Ok(user_id)
}

// ---------------------------------------------------------------------------
// Validation and numeric helpers
// ---------------------------------------------------------------------------

pub(super) fn parse_creator_key(key: &str) -> Option<i64> {
    let parts: Vec<&str> = key.split(':').collect();
    if parts.len() != 2
        || parts[0] != "creator"
        || parts[1].is_empty()
        || !parts[1].chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    parts[1].parse().ok()
}

pub(super) fn parse_series_key(key: &str) -> Option<i64> {
    let (prefix, separator, suffix) = match key.find(':') {
        Some(index) => (&key[..index], ":", &key[index + 1..]),
        None => (key, "", ""),
    };
    if separator.is_empty()
        || prefix != "thread"
        || suffix.is_empty()
        || !suffix.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    suffix.parse().ok()
}

pub(super) fn split_keys(raw: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for part in raw.split(',') {
        let key = part.trim();
        if !key.is_empty() && seen.insert(key.to_string()) {
            out.push(key.to_string());
        }
    }
    out
}

pub(super) fn validate_summary_keys(raw: Option<&str>) -> Result<Vec<String>, ApiError> {
    let raw = raw
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            bad_request("keys must be a non-empty comma-separated list of creator keys")
        })?;
    let keys = split_keys(raw);
    if keys.is_empty() {
        return Err(bad_request(
            "keys must be a non-empty comma-separated list of creator keys",
        ));
    }
    if keys.len() > MAX_CREATOR_KEYS {
        return Err(bad_request(format!(
            "keys may list at most {MAX_CREATOR_KEYS} creators per request"
        )));
    }
    for key in &keys {
        if parse_creator_key(key).is_none() {
            return Err(bad_request(format!(
                "Invalid creator key {key:?}: expected creator:<external-person-id> (stable ComicVine person id, no display names)"
            )));
        }
    }
    Ok(keys)
}

pub(super) fn validate_comparison_keys(raw: Option<&str>) -> Result<Vec<String>, ApiError> {
    let message = "keys must be a comma-separated list of 2-4 canonical creator keys";
    let raw = raw
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| bad_request(message))?;
    let keys = split_keys(raw);
    if keys.is_empty() {
        return Err(bad_request(message));
    }
    if keys.len() < MIN_COMPARISON_CREATORS || keys.len() > MAX_COMPARISON_CREATORS {
        return Err(bad_request(format!(
            "keys must contain 2 to 4 creator keys, got {}",
            keys.len()
        )));
    }
    for key in &keys {
        if parse_creator_key(key).is_none() {
            return Err(bad_request(format!(
                "Invalid creator key {key:?}: expected creator:<external-person-id> (stable ComicVine person id, no display names)"
            )));
        }
    }
    Ok(keys)
}

/// Python `round(value, places)` on binary floats: round half to even on the
/// exact binary value (so 4.175, stored just below the tie, rounds to 4.17).
///
/// Rust's `{:.N}` float formatting is exact, so the digits below are the true
/// decimal expansion of the double; a tie exists only when they are exactly `5`
/// followed by zeros.
pub(super) fn round_half_even(value: f64, places: i32) -> f64 {
    if !value.is_finite() || !(0..=15).contains(&places) {
        return value;
    }
    let places_usize = places as usize;
    let text = format!("{:.*}", places_usize + 120, value.abs());
    let (int_part, frac_part) = text.split_once('.').unwrap_or((text.as_str(), ""));
    let kept = &frac_part[..places_usize];
    let rest = frac_part[places_usize..].bytes().collect::<Vec<u8>>();
    let Ok(mut digits) = format!("{int_part}{kept}").parse::<u128>() else {
        return value;
    };
    let round_up = match rest.first() {
        Some(b'5') => {
            if rest[1..].iter().any(|digit| *digit != b'0') {
                true
            } else {
                digits % 2 == 1
            }
        }
        Some(digit) => *digit > b'5',
        None => false,
    };
    if round_up {
        digits += 1;
    }
    let magnitude = digits as f64 / 10_f64.powi(places);
    magnitude.copysign(value)
}

pub(super) fn round2(value: f64) -> f64 {
    round_half_even(value, 2)
}

pub(super) fn round3(value: f64) -> f64 {
    round_half_even(value, 3)
}

pub(super) fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

pub(super) fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[middle]
    } else {
        (sorted[middle - 1] + sorted[middle]) / 2.0
    }
}

#[allow(dead_code)]
pub(super) fn pstdev(values: &[f64]) -> f64 {
    if values.len() <= 1 {
        return 0.0;
    }
    let average = mean(values);
    (values
        .iter()
        .map(|value| (value - average).powi(2))
        .sum::<f64>()
        / values.len() as f64)
        .sqrt()
}

pub(super) fn iso_timestamp(value: &DateTime<Utc>) -> String {
    value.to_rfc3339()
}
