//! Authentication business logic for the Rust v2 first-party auth surface.
//!
//! Behavior mirrors `app/api/auth.py` and `app/auth.py`: bcrypt credentials,
//! HS256 access/refresh JWTs sharing one `jti`, database-backed login lockout,
//! revocation by `jti`, and password-epoch invalidation. Password recovery,
//! including single-use token consumption and Gmail SMTP delivery, is native
//! here; see [`crate::auth::mailer`] and [`crate::auth::BackgroundTasks`].

use std::sync::Arc;

use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};

use crate::auth::{
    dto::{Claims, LoginRequest, RegisterRequest, TokenResponse, UserData, UserResponse},
    error::{AuthError, AuthResult},
    utils::{generate_token, hash_password_blocking, token_digest, verify_password_blocking},
};
use crate::db::{checkout, query_error, query_one_optional};
use crate::AppState;

const ALGORITHM: Algorithm = Algorithm::HS256;
const MAX_USERNAME_FAILURES: i64 = 5;
const MAX_IP_FAILURES: i64 = 10;
/// Advisory-lock domain for per-username login lockout serialization (#4746).
///
/// Lock domains keep per-username and per-IP advisory locks in disjoint
/// namespaces, so a lock in one dimension can never alias the other. Fixed
/// username-then-IP acquisition is then deadlock-free: an attempt waiting on
/// a username lock holds nothing yet, and an attempt waiting on an IP lock
/// holds only its username lock.
const LOCK_DOMAIN_USERNAME: i32 = 4_746_001;
/// Advisory-lock domain for per-client-IP login lockout serialization (#4746).
const LOCK_DOMAIN_IP: i32 = 4_746_002;

/// Failure counts for one login attempt: recent failures for the account and
/// for the client address. Shared by the optimistic gate and the serialized
/// recount so both phases decide on identical SQL. Bind only the username and
/// client address; the plaintext password never reaches PostgreSQL.
const FAILURE_COUNTS_SQL: &str = "SELECT \
    (SELECT count(*) FROM failed_login_attempts \
     WHERE username = $1 AND attempted_at >= NOW() - INTERVAL '15 minutes'), \
    (SELECT count(*) FROM failed_login_attempts \
     WHERE ip_address = $2 AND attempted_at >= NOW() - INTERVAL '30 minutes')";

/// Static synthetic bcrypt cost-12 hash for unknown accounts. There is no
/// account using this digest. Avoid lazy generation, which would make the
/// very first missing-user login measurably slower than every later request.
pub(crate) const UNKNOWN_ACCOUNT_BCRYPT_HASH: &str =
    "$2b$12$r0ZbLBzmr2toxR/aBGO75uh1uNrTLhTHJjce/iCVup/sztzLEyTUy";

/// Known and unknown usernames each perform one password verification.
async fn verify_unknown_account_password(password: &str) -> AuthResult<()> {
    let _ = verify_password_blocking(
        password.to_string(),
        UNKNOWN_ACCOUNT_BCRYPT_HASH.to_string(),
    )
    .await?;
    Ok(())
}

/// Account lifecycle service. Stateless beyond the shared application pool.
pub struct AuthService {
    state: Arc<AppState>,
}

impl AuthService {
    /// Create a service bound to the process application state.
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state }
    }

    /// Register a new account and issue an initial token pair.
    pub async fn register(&self, request: &RegisterRequest) -> AuthResult<TokenResponse> {
        if request.username.contains('@') {
            return Err(AuthError::InvalidUsername);
        }
        let password_hash = hash_password_blocking(request.password.clone()).await?;

        let connection = checkout(&self.state).await?;
        let existing = connection
            .query_opt(
                "SELECT username, email FROM users WHERE username = $1 OR email = $2 LIMIT 1",
                &[&request.username, &request.email],
            )
            .await
            .map_err(query_error)?;
        if let Some(row) = existing {
            let username: String = row.get(0);
            if username == request.username {
                return Err(AuthError::UsernameExists);
            }
            return Err(AuthError::EmailExists);
        }

        let inserted = connection
            .query_opt(
                "INSERT INTO users (username, email, password_hash, is_admin, created_at) \
                 VALUES ($1, $2, $3, false, NOW()) \
                 ON CONFLICT DO NOTHING RETURNING id",
                &[&request.username, &request.email, &password_hash],
            )
            .await
            .map_err(query_error)?;
        inserted.ok_or(AuthError::UserExists)?;
        drop(connection);

        self.issue_tokens(&request.username, 0).await
    }

    /// Authenticate a username/password pair.
    ///
    /// # Lockout linearization (#4746)
    ///
    /// Login runs in two short database phases separated by lock-free bcrypt
    /// verification on tokio's blocking pool. Phase 1 is an optimistic gate
    /// (failure counts, then the user row) that runs without a transaction
    /// and skips bcrypt when the account is already locked. Phase 2 is the
    /// authoritative decision: one transaction takes per-username and per-IP
    /// transaction advisory locks, recounts under the locks, and then either
    /// conditionally records the failure or clears the account's failures
    /// before committing. A login that is locked when Phase 2 recounts —
    /// including one whose correct password raced the lock — is rejected with
    /// the same non-enumerating 401 and records nothing, exactly like a login
    /// that was already locked in Phase 1. Concurrent attempts therefore
    /// linearize to a sequential interleaving instead of racing the count.
    ///
    /// Neither phase holds a pooled connection across the ~100 ms of bcrypt
    /// CPU. Unknown accounts and rows without a password hash still pay one
    /// dummy verification, so known, unknown and locked responses stay
    /// indistinguishable and locked logins never advance the audit count.
    ///
    /// # Statement budget
    ///
    /// Bounded and independent of attempt history: Phase 1 issues at most 2
    /// application statements (combined counts, user fetch); Phase 2 issues
    /// 4 application statements plus `BEGIN`/`COMMIT` transaction control
    /// (two advisory locks, recount, one insert or delete); checkout liveness
    /// probes are infrastructure and excluded here. Total 6 application + 2
    /// transaction control = 8. Counts are indexed by
    /// `ix_failed_login_username_time` / `ix_failed_login_ip_time`, so they
    /// stay range scans as history grows. Only the username and client
    /// address are bound; the plaintext password never reaches PostgreSQL.
    pub async fn login(
        &self,
        request: &LoginRequest,
        client_ip: &str,
    ) -> AuthResult<TokenResponse> {
        if request.username.contains('@') {
            return Err(AuthError::EmailLogin);
        }

        // Phase 1 (optimistic gate): combined counts, then the user row, on
        // one short checkout with no transaction. A concurrent login that
        // inserts after these reads is still seen by the authoritative
        // recount in Phase 2, so this snapshot is never trusted for the
        // outcome.
        let (password_hash, password_epoch) = {
            let connection = checkout(&self.state).await?;
            let counts = connection
                .query_one(FAILURE_COUNTS_SQL, &[&request.username, &client_ip])
                .await
                .map_err(query_error)?;
            if counts.get::<_, i64>(0) >= MAX_USERNAME_FAILURES
                || counts.get::<_, i64>(1) >= MAX_IP_FAILURES
            {
                return Err(AuthError::InvalidCredentials);
            }
            match self
                .user_by_username(&connection, &request.username)
                .await?
            {
                Some(user) => (user.password_hash, user.password_epoch),
                None => (None, 0),
            }
        };
        // The pool checkout ended with the block above. Bcrypt below runs
        // with no connection held, so slow password verification cannot
        // starve the bounded pool.

        let verified = match password_hash.as_deref() {
            Some(password_hash) => {
                verify_password_blocking(request.password.clone(), password_hash.to_string())
                    .await?
            }
            None => {
                verify_unknown_account_password(&request.password).await?;
                false
            }
        };

        // Phase 2 (serialized decision): advisory locks first so the recount
        // observes every committed failure for this account and address,
        // then a single conditional write in the same transaction.
        let mut connection = checkout(&self.state).await?;
        let transaction = connection.transaction().await.map_err(query_error)?;
        transaction
            .execute(
                "SELECT pg_advisory_xact_lock($1, hashtext($2))",
                &[&LOCK_DOMAIN_USERNAME, &request.username],
            )
            .await
            .map_err(query_error)?;
        transaction
            .execute(
                "SELECT pg_advisory_xact_lock($1, hashtext($2))",
                &[&LOCK_DOMAIN_IP, &client_ip],
            )
            .await
            .map_err(query_error)?;
        let counts = transaction
            .query_one(FAILURE_COUNTS_SQL, &[&request.username, &client_ip])
            .await
            .map_err(query_error)?;
        if counts.get::<_, i64>(0) >= MAX_USERNAME_FAILURES
            || counts.get::<_, i64>(1) >= MAX_IP_FAILURES
        {
            // Returning drops the transaction uncommitted: a locked login
            // records nothing, preserving the sequential lockout contract.
            return Err(AuthError::InvalidCredentials);
        }
        if verified {
            transaction
                .execute(
                    "DELETE FROM failed_login_attempts WHERE username = $1",
                    &[&request.username],
                )
                .await
                .map_err(query_error)?;
            transaction.commit().await.map_err(query_error)?;
            return self.issue_tokens(&request.username, password_epoch).await;
        }
        transaction
            .execute(
                "INSERT INTO failed_login_attempts (username, ip_address, attempted_at) VALUES ($1, $2, NOW())",
                &[&request.username, &client_ip],
            )
            .await
            .map_err(|error| {
                // Operational evidence for SQLSTATE without ever logging inputs,
                // the attempted username, client IP, password or database URL.
                if let Some(db_error) = error.as_db_error() {
                    tracing::error!(
                        sqlstate = db_error.code().code(),
                        operation = "auth_failed_attempt_insert",
                        "native authentication write failed"
                    );
                } else {
                    tracing::error!(
                        operation = "auth_failed_attempt_insert",
                        "native authentication write failed (driver/transport)"
                    );
                }
                AuthError::from(query_error(error))
            })?;
        transaction.commit().await.map_err(query_error)?;
        Err(AuthError::InvalidCredentials)
    }

    /// Rotate a refresh token, revoking its predecessor to detect replay.
    pub async fn refresh(&self, refresh_token: &str) -> AuthResult<TokenResponse> {
        let claims = decode_claims(
            refresh_token,
            self.state.jwt_secret.as_bytes(),
            Some("refresh"),
        )
        .map_err(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            AuthError::InvalidRefreshToken
        })?;
        let connection = checkout(&self.state).await?;
        let row = query_one_optional(
            &self.state,
            connection,
            "SELECT u.id, u.username, \
             COALESCE(trunc(extract(epoch FROM u.password_changed_at))::bigint, 0), \
             EXISTS(SELECT 1 FROM revoked_tokens r WHERE r.jti = $2) \
             FROM users u WHERE u.username = $1 LIMIT 1",
            &[&claims.sub, &claims.jti],
        )
        .await?;
        let row = row.ok_or(AuthError::RefreshUserNotFound)?;
        if row.get::<_, bool>(3) {
            return Err(AuthError::RefreshTokenRevoked);
        }
        let password_epoch: i64 = row.get(2);
        if claims.pc < password_epoch {
            return Err(AuthError::PasswordChanged);
        }
        let user_id: i32 = row.get(0);

        if !self.revoke_jti(user_id, &claims.jti, claims.exp).await? {
            return Err(AuthError::RefreshTokenRevoked);
        }
        self.issue_tokens(&claims.sub, password_epoch).await
    }

    /// Revoke the presented access token. Invalid tokens still log out cleanly.
    pub async fn logout(&self, access_token: &str) -> AuthResult<()> {
        let Ok(claims) = decode_claims(
            access_token,
            self.state.jwt_secret.as_bytes(),
            Some("access"),
        ) else {
            return Ok(());
        };
        let connection = checkout(&self.state).await?;
        let user_id = connection
            .query_opt(
                "SELECT id FROM users WHERE username = $1 LIMIT 1",
                &[&claims.sub],
            )
            .await
            .map_err(query_error)?
            .map(|row| row.get::<_, i32>(0));
        if let Some(user_id) = user_id {
            drop(connection);
            self.revoke_jti(user_id, &claims.jti, claims.exp).await?;
        }
        Ok(())
    }

    /// Return the authenticated account profile.
    pub async fn get_user_info(&self, user_id: i32) -> AuthResult<UserResponse> {
        let connection = checkout(&self.state).await?;
        let row = connection
            .query_opt(
                "SELECT id, username, email, is_admin, is_admin AND can_edit_comicvine FROM users WHERE id = $1 LIMIT 1",
                &[&user_id],
            )
            .await
            .map_err(query_error)?;
        let row = row.ok_or(AuthError::UserNotFound)?;
        Ok(UserResponse {
            id: row.get(0),
            username: row.get(1),
            email: row.get(2),
            is_admin: row.get(3),
            can_edit_comicvine: row.get(4),
        })
    }

    async fn user_by_username(
        &self,
        connection: &deadpool_postgres::Object,
        username: &str,
    ) -> AuthResult<Option<UserData>> {
        let row = connection
            .query_opt(
                "SELECT id, username, email, password_hash, is_admin, \
                 COALESCE(trunc(extract(epoch FROM password_changed_at))::bigint, 0) \
                 FROM users WHERE username = $1 LIMIT 1",
                &[&username],
            )
            .await
            .map_err(query_error)?;
        Ok(row.map(|row| UserData {
            id: row.get(0),
            username: row.get(1),
            email: row.get(2),
            password_hash: row.get(3),
            is_admin: row.get(4),
            password_epoch: row.get(5),
        }))
    }

    async fn revoke_jti(&self, user_id: i32, jti: &str, expires_at: i64) -> AuthResult<bool> {
        let connection = checkout(&self.state).await?;
        let expires_at = expires_at as f64;
        let inserted = connection
            .execute(
                "INSERT INTO revoked_tokens (user_id, jti, revoked_at, expires_at) \
                 VALUES ($1, $2, NOW(), to_timestamp($3)) ON CONFLICT (jti) DO NOTHING",
                &[&user_id, &jti, &expires_at],
            )
            .await
            .map_err(query_error)?;
        Ok(inserted > 0)
    }

    async fn issue_tokens(&self, username: &str, password_epoch: i64) -> AuthResult<TokenResponse> {
        let jti = generate_token(32);
        let access = Claims::access(
            username,
            &jti,
            password_epoch,
            self.state.access_token_expire_minutes,
        );
        let refresh = Claims::refresh(
            username,
            &jti,
            password_epoch,
            self.state.refresh_token_expire_days,
        );
        let access_token = encode_token(&access, self.state.jwt_secret.as_bytes())?;
        let refresh_token = encode_token(&refresh, self.state.jwt_secret.as_bytes())?;
        Ok(TokenResponse::bearer(access_token, refresh_token))
    }
}

fn encode_token(claims: &Claims, secret: &[u8]) -> AuthResult<String> {
    let key = EncodingKey::from_secret(secret).map_err(|error| {
        tracing::error!("token signing key initialization failed: {error}");
        AuthError::InternalError
    })?;
    encode(&Header::new(ALGORITHM), claims, &key).map_err(|error| {
        tracing::error!("token encoding failed: {error}");
        AuthError::InternalError
    })
}

/// Decode and validate a JWT, optionally requiring a specific token `type`.
pub fn decode_claims(
    token: &str,
    secret: &[u8],
    expected_type: Option<&str>,
) -> AuthResult<Claims> {
    let mut validation = Validation::new(ALGORITHM);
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
        AuthError::InvalidToken
    })?;
    let claims = decode::<Claims>(token, &key, &validation)
        .map_err(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            AuthError::InvalidToken
        })?
        .claims;
    if claims.sub.is_empty() || claims.jti.is_empty() {
        return Err(AuthError::InvalidToken);
    }
    if expected_type.is_some_and(|expected| claims.token_type != expected) {
        return Err(AuthError::InvalidToken);
    }
    if claims.exp < jsonwebtoken::get_current_timestamp() as i64 {
        return Err(AuthError::InvalidToken);
    }
    Ok(claims)
}

/// Password-recovery service. Delivery is performed by the native mailer, so the
/// HTTP surface no longer depends on the Python mailer path.
pub struct PasswordResetService {
    state: Arc<AppState>,
}

/// Everything the mailer needs for one reset message. The raw token is only
/// held in memory for the delivery attempt and is never persisted or logged.
pub struct ResetDelivery {
    pub recipient_email: String,
    pub username: String,
    pub token: String,
    pub expires_at: chrono::DateTime<chrono::Utc>,
}

impl PasswordResetService {
    /// Create a service bound to the process application state.
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state }
    }

    /// Store a single-use reset digest and return the delivery payload.
    pub async fn begin_reset(&self, email: &str) -> AuthResult<Option<ResetDelivery>> {
        let connection = checkout(&self.state).await?;
        let user = connection
            .query_opt(
                "SELECT id, username FROM users WHERE email = $1 LIMIT 1",
                &[&email],
            )
            .await
            .map_err(query_error)?;
        let Some(user) = user else {
            return Ok(None);
        };
        let user_id: i32 = user.get(0);
        let username: String = user.get(1);
        let raw_token = generate_token(43);
        let digest = token_digest(&raw_token);
        let expires_at = chrono::Utc::now() + chrono::Duration::minutes(30);
        let mut connection = connection;
        let transaction = connection.transaction().await.map_err(query_error)?;
        transaction
            .execute(
                "DELETE FROM password_reset_tokens WHERE user_id = $1",
                &[&user_id],
            )
            .await
            .map_err(query_error)?;
        transaction
            .execute(
                "INSERT INTO password_reset_tokens \
                 (user_id, token_digest, expires_at, created_at) \
                 VALUES ($1, $2, to_timestamp($3), NOW())",
                &[&user_id, &digest, &(expires_at.timestamp() as f64)],
            )
            .await
            .map_err(query_error)?;
        transaction.commit().await.map_err(query_error)?;
        Ok(Some(ResetDelivery {
            recipient_email: email.to_string(),
            username,
            token: raw_token,
            expires_at,
        }))
    }

    /// Consume a reset token, rotate the password hash and bump the credential epoch.
    pub async fn complete_reset(&self, token: &str, new_password: &str) -> AuthResult<()> {
        let digest = token_digest(token);
        let mut connection = checkout(&self.state).await?;
        let transaction = connection.transaction().await.map_err(query_error)?;
        // Consume the single-use token before hashing. An anonymous caller can
        // submit arbitrary tokens, so the cheap indexed reject must happen
        // before the cost-12 bcrypt hash, not after it. The conditional UPDATE
        // is atomic under concurrency, and a rollback below restores `used_at`
        // if hashing or the password update fails.
        let consumed = transaction
            .query_opt(
                "UPDATE password_reset_tokens SET used_at = NOW() \
                 WHERE token_digest = $1 AND used_at IS NULL AND expires_at > NOW() \
                 RETURNING user_id",
                &[&digest],
            )
            .await
            .map_err(query_error)?;
        let Some(row) = consumed else {
            return Err(AuthError::InvalidResetToken);
        };
        let user_id: i32 = row.get(0);
        let password_hash = hash_password_blocking(new_password.to_string()).await?;
        transaction
            .execute(
                "UPDATE users SET password_hash = $1, password_changed_at = NOW() WHERE id = $2",
                &[&password_hash, &user_id],
            )
            .await
            .map_err(query_error)?;
        transaction.commit().await.map_err(query_error)?;
        Ok(())
    }
}
