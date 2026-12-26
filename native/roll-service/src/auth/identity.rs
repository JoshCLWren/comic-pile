//! Python access-token semantics and opaque, verified owner identity.
use crate::{ApiError, AppState};
use axum::{extract::FromRequestParts, http::request::Parts};
use jsonwebtoken::{decode, Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

/// Can only be constructed after signature, revocation and password epoch checks.
#[derive(Clone, Copy)]
pub struct AuthenticatedUser {
    id: i32,
}
impl AuthenticatedUser {
    pub fn id(&self) -> i32 {
        self.id
    }

    #[cfg(test)]
    pub(crate) fn for_test(id: i32) -> Self {
        Self { id }
    }

    pub(crate) fn from_id(id: i32) -> Self {
        Self { id }
    }
}

fn unauthorized(detail: &'static str) -> ApiError {
    ApiError::Unauthorized(detail.to_string())
}

fn bearer(parts: &Parts) -> Result<&str, ApiError> {
    let value = parts
        .headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| unauthorized("Not authenticated"))?;
    let (scheme, token) = value.split_once(' ').unwrap_or((value, ""));
    if !scheme.eq_ignore_ascii_case("bearer") || token.is_empty() {
        return Err(unauthorized("Not authenticated"));
    }
    Ok(token)
}

struct AccessClaims {
    username: String,
    jti: String,
    password_epoch: Value,
}
/// Signature-validated access-token claims that still require a PostgreSQL
/// revocation and credential-epoch check.
///
/// A handler that already folds the user/revocation/epoch lookup into its own
/// single owner-scoped statement uses this extractor so the request keeps one
/// issued SQL statement including authentication. Never treat these claims as
/// an authenticated owner on their own.
pub struct VerifiedAccessClaims(AccessClaims);

impl VerifiedAccessClaims {
    /// Token subject used to resolve the one owned user row.
    pub fn username(&self) -> &str {
        &self.0.username
    }

    /// Token id used to resolve revocation state.
    pub fn jti(&self) -> &str {
        &self.0.jti
    }

    /// `pc` credential epoch as Python interprets it; absent means zero.
    pub fn expected_epoch(&self) -> Result<i64, ApiError> {
        if self.0.password_epoch.is_null() {
            return Ok(0);
        }
        integer(&self.0.password_epoch)
            .ok_or(ApiError::Internal("Internal Server Error".to_string()))
    }

    /// Build verified claims for a disposable-database test.
    #[cfg(test)]
    pub(crate) fn for_test(username: &str, jti: &str, password_epoch: i64) -> Self {
        Self(AccessClaims {
            username: username.to_string(),
            jti: jti.to_string(),
            password_epoch: Value::from(password_epoch),
        })
    }
}

/// The folded-authentication CTEs for a one-statement owner-scoped resource.
///
/// The resource binds `$1` (token subject), `$2` (token id) and `$3` (the
/// token's credential epoch). `me` resolves to the one owned user id only
/// when the token is neither revoked nor older than the stored credential
/// epoch, so a rejected credential produces no owned rows instead of a second
/// statement. The caller validates the folded row with
/// [`validate_folded_auth`].
pub const FOLDED_AUTH_CTES: &str = r#"auth AS (
    SELECT u.id AS user_id,
           COALESCE(trunc(extract(epoch FROM u.password_changed_at))::bigint, 0) AS password_epoch,
           EXISTS(SELECT 1 FROM revoked_tokens r WHERE r.jti = $2) AS revoked
    FROM users u
    WHERE u.username = $1
    LIMIT 1
),
me AS (
    SELECT (SELECT user_id FROM auth WHERE NOT revoked AND password_epoch <= $3) AS user_id
)"#;

/// The authentication facts one folded statement must resolve.
#[derive(Clone, Debug, Deserialize)]
pub struct FoldedAuthRow {
    /// The stored credential epoch, in whole seconds since the epoch.
    pub password_epoch: i64,
    /// Whether the presented token id has been revoked.
    pub revoked: bool,
}

/// Apply the revocation and credential-epoch checks to a folded auth row.
///
/// This is the single-statement counterpart of [`authenticate_claims`]: the
/// owner lookup already happened inside the resource's own statement, so only
/// the facts that statement produced are checked here.
pub fn validate_folded_auth(
    claims: &VerifiedAccessClaims,
    auth: Option<&FoldedAuthRow>,
) -> Result<(), ApiError> {
    let auth = auth.ok_or_else(|| unauthorized("User not found"))?;
    if auth.revoked {
        return Err(unauthorized("Token has been revoked"));
    }
    if claims.expected_epoch()? < auth.password_epoch {
        return Err(unauthorized("Password changed; please sign in again."));
    }
    Ok(())
}

fn claims(token: &str, secret: &[u8]) -> Result<AccessClaims, ApiError> {
    let invalid = || unauthorized("Invalid or expired token");
    let mut validation = Validation::new(Algorithm::HS256);
    // Verify the HS256 signature with the library, then reproduce python-jose's
    // optional claim rules explicitly (its int() accepts string NumericDates).
    validation.required_spec_claims.clear();
    validation.validate_exp = false;
    validation.validate_nbf = false;
    validation.validate_aud = false;
    validation.leeway = 0;
    let key = DecodingKey::from_secret(secret).map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        invalid()
    })?;
    let payload = decode::<Value>(token, &key, &validation)
        .map_err(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            invalid()
        })?
        .claims;
    let now = jsonwebtoken::get_current_timestamp() as i64;
    for field in ["iat", "nbf", "exp"] {
        if let Some(value) = payload.get(field) {
            let numeric = integer(value).ok_or_else(|| match value {
                Value::Null | Value::Array(_) | Value::Object(_) => {
                    unauthorized("Invalid token format")
                }
                _ => invalid(),
            })?;
            if (field == "exp" && numeric < now) || (field == "nbf" && numeric > now) {
                return Err(invalid());
            }
        }
    }
    if payload.get("aud").is_some()
        || payload.get("at_hash").is_some()
        || ["sub", "jti"]
            .iter()
            .any(|field| payload.get(field).is_some_and(|v| !v.is_string()))
    {
        return Err(invalid());
    }
    let username = payload
        .get("sub")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let Some(username) = username else {
        return Err(unauthorized("Invalid authentication credentials"));
    };
    if payload.get("type").and_then(Value::as_str) != Some("access") {
        return Err(unauthorized("Invalid authentication credentials"));
    }
    let jti = payload
        .get("jti")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| unauthorized("Token has been revoked"))?;
    let password_epoch = payload.get("pc").cloned().unwrap_or(Value::Null);
    Ok(AccessClaims {
        username: username.into(),
        jti: jti.into(),
        password_epoch,
    })
}

// Match int() on the scalar epochs emitted by Python (including numeric strings).
fn integer(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_i64().or_else(|| {
            n.as_f64()
                .filter(|v| v.is_finite() && *v >= i64::MIN as f64 && *v < i64::MAX as f64)
                .map(|v| v as i64)
        }),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(v) => Some(i64::from(*v)),
        _ => None,
    }
}

/// Authentication performs no reading writes and never rotates refresh credentials.
pub async fn authenticate(state: &AppState, token: &str) -> Result<AuthenticatedUser, ApiError> {
    let claims = claims(token, state.jwt_secret.as_bytes())?;
    authenticate_claims(state, &VerifiedAccessClaims(claims)).await
}

/// Apply the PostgreSQL revocation and credential-epoch checks to verified claims.
///
/// This is the only place an owner identity is minted from token claims. Callers
/// that fold the same lookup into one owner-scoped statement validate its
/// `revoked`/`password_epoch` result with [`VerifiedAccessClaims::expected_epoch`]
/// instead of calling this helper, so they do not issue a second statement.
pub async fn authenticate_claims(
    state: &AppState,
    claims: &VerifiedAccessClaims,
) -> Result<AuthenticatedUser, ApiError> {
    let connection = crate::db::checkout(state).await?;
    let row = crate::db::query_one_optional(state, connection,
        "SELECT u.id, COALESCE(trunc(extract(epoch FROM u.password_changed_at))::bigint, 0), EXISTS(SELECT 1 FROM revoked_tokens r WHERE r.jti = $2) FROM users u WHERE u.username = $1 LIMIT 1",
        &[&claims.username(), &claims.jti()]).await?
        .ok_or_else(|| unauthorized("User not found"))?;
    if row.get::<_, bool>(2) {
        return Err(unauthorized("Token has been revoked"));
    }
    if claims.expected_epoch()? < row.get::<_, i64>(1) {
        return Err(unauthorized("Password changed; please sign in again."));
    }
    Ok(AuthenticatedUser { id: row.get(0) })
}

/// How long the authenticated-session check took for one request (#7944).
///
/// Every authenticated handler resolves [`AuthenticatedUser`] from this same
/// extractor, so the one record below is the single place a request's session
/// wait is measured. The ingress installs a shared slot before dispatch and
/// reads it back after the response, so the duration lands on the completed
/// request's own log line. Only a duration is kept, never the token or the
/// identity.
#[derive(Clone, Debug, Default)]
pub struct SessionWait(std::sync::Arc<std::sync::OnceLock<std::time::Duration>>);

impl SessionWait {
    /// Record the measured session wait.
    pub fn record(&self, elapsed: std::time::Duration) {
        let _ = self.0.set(elapsed);
    }

    /// The measured session wait, for ingress logging.
    pub fn elapsed(&self) -> Option<std::time::Duration> {
        self.0.get().copied()
    }
}

impl FromRequestParts<Arc<AppState>> for VerifiedAccessClaims {
    type Rejection = ApiError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        Ok(Self(claims(bearer(parts)?, state.jwt_secret.as_bytes())?))
    }
}

impl FromRequestParts<Arc<AppState>> for AuthenticatedUser {
    type Rejection = ApiError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let started = std::time::Instant::now();
        let user = authenticate(state, bearer(parts)?).await?;
        let elapsed = started.elapsed();
        if let Some(slot) = parts.extensions.get::<SessionWait>() {
            slot.record(elapsed);
        } else {
            let slot = SessionWait::default();
            slot.record(elapsed);
            parts.extensions.insert(slot);
        }
        Ok(user)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use jsonwebtoken::{encode, EncodingKey, Header};
    use serde_json::json;

    #[test]
    fn reject_wrong_algorithm_wrong_signature_and_unsigned_credentials() {
        let payload = json!({"sub":"reader", "jti":"test-jti", "type":"access"});
        let key = EncodingKey::from_secret(b"synthetic-test-key").unwrap();
        let hs256 = encode(&Header::new(Algorithm::HS256), &payload, &key).unwrap();
        assert!(claims(&hs256, b"synthetic-test-key").is_ok());
        let wrong_key = claims(&hs256, b"other-key").err().unwrap();
        assert_eq!(wrong_key.status(), StatusCode::UNAUTHORIZED);
        let hs384 = encode(&Header::new(Algorithm::HS384), &payload, &key).unwrap();
        assert!(claims(&hs384, b"synthetic-test-key").is_err());
        assert!(claims("eyJhbGciOiJub25lIn0.e30.", b"synthetic-test-key").is_err());
    }

    /// The single-statement counterpart of [`authenticate_claims`] must apply
    /// the same revocation and credential-epoch rules to the folded row.
    #[test]
    fn folded_auth_rows_follow_the_same_rules_as_the_two_statement_path() {
        let claims = VerifiedAccessClaims::for_test("reader", "test-jti", 100);
        let live = FoldedAuthRow {
            password_epoch: 100,
            revoked: false,
        };
        assert!(validate_folded_auth(&claims, Some(&live)).is_ok());
        assert!(validate_folded_auth(&claims, None).is_err());
        assert_eq!(
            validate_folded_auth(
                &claims,
                Some(&FoldedAuthRow {
                    password_epoch: 100,
                    revoked: true,
                })
            )
            .unwrap_err()
            .detail(),
            "Token has been revoked"
        );
        assert_eq!(
            validate_folded_auth(
                &claims,
                Some(&FoldedAuthRow {
                    password_epoch: 101,
                    revoked: false,
                })
            )
            .unwrap_err()
            .detail(),
            "Password changed; please sign in again."
        );
    }
}
