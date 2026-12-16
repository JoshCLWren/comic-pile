//! Seeded test users: authenticated fixtures without the bcrypt register
//! round trip.
//!
//! Most HTTP suites register a reader only so the suite can act as that
//! reader; the registration flow itself is covered by the dedicated auth
//! suites, which keep using the real endpoint. Paying a cost-12 bcrypt hash
//! (plus the register rate-limiter bucket) per setup in every unrelated
//! suite made loaded runs slow and flaky (#7068). [`seed_user`] inserts the
//! same `users` row the register service writes — carrying a precomputed
//! cost-12 hash of [`SEEDED_PASSWORD`], so a later login with that password
//! still verifies — and mints an access token with the state's own secret
//! and lifetime, exactly as `AuthService::register`/`login` issue one.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::{auth::dto::Claims, auth::utils, db, AppState};

/// Password every seeded user shares; the suites already used this literal.
pub const SEEDED_PASSWORD: &str = "correct-horse-battery";

/// Precomputed bcrypt `$2b$` cost-12 hash of [`SEEDED_PASSWORD`], generated
/// once so no test pays hashing CPU to create a fixture user.
pub const SEEDED_PASSWORD_HASH: &str =
    "$2b$12$2Vk6rFtcIuLZlOdv7eyTq.g7mNMQTb.d8KJuPET2ke4upQhx.vHQ6";

/// Insert `username` with the seeded password hash and return the same
/// `(access_token, csrf_token, user_id)` triple the register endpoint
/// helpers returned, so callers keep their existing signatures.
pub async fn seed_user(state: &AppState, username: &str) -> (String, String, i32) {
    let connection = db::checkout(state).await.expect("seed user connection");
    let user_id: i32 = connection
        .query_one(
            "INSERT INTO users (username, email, password_hash, is_admin, created_at) \
             VALUES ($1, $2, $3, false, NOW()) RETURNING id",
            &[
                &username,
                &format!("{username}@example.com"),
                &SEEDED_PASSWORD_HASH,
            ],
        )
        .await
        .expect("seed user row")
        .get(0);
    drop(connection);

    let claims = Claims::access(
        username,
        &utils::generate_token(32),
        0,
        state.access_token_expire_minutes,
    );
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &claims,
        &jsonwebtoken::EncodingKey::from_secret(state.jwt_secret.as_bytes())
            .expect("seed signing key"),
    )
    .expect("seed access token");
    (token, utils::generate_csrf_token(), user_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The precomputed hash must stay paired with [`SEEDED_PASSWORD`]: suites
    /// that log a seeded user in rely on it verifying (and wrong passwords
    /// failing), without any suite paying to hash it again.
    #[test]
    fn seeded_hash_verifies_the_seeded_password_only() {
        assert!(
            crate::auth::verify_password(SEEDED_PASSWORD, SEEDED_PASSWORD_HASH).unwrap(),
            "seeded hash must verify the seeded password"
        );
        assert!(
            !crate::auth::verify_password("wrong-password", SEEDED_PASSWORD_HASH).unwrap(),
            "seeded hash must reject other passwords"
        );
    }
}
