//! Route registration for the `auth` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route("/api/v2/auth/register", post(auth::handlers::register))
        .route("/api/v2/auth/login", post(auth::handlers::login))
        .route("/api/v2/auth/refresh", post(auth::handlers::refresh))
        .route("/api/v2/auth/logout", post(auth::handlers::logout))
        .route("/api/v2/auth/csrf", get(auth::handlers::csrf))
        .route("/api/v2/auth/me", get(auth::handlers::me))
        .route(
            "/api/v2/auth/forgot-password",
            post(auth::handlers::forgot_password),
        )
        .route(
            "/api/v2/auth/reset-password",
            post(auth::handlers::reset_password),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::auth::dto::register_documentation,
        crate::auth::dto::login_documentation,
        crate::auth::dto::refresh_documentation,
        crate::auth::dto::logout_documentation,
        crate::auth::dto::csrf_documentation,
        crate::auth::dto::me_documentation,
        crate::auth::dto::forgot_password_documentation,
        crate::auth::dto::reset_password_documentation,
    ),
    components(schemas(
        crate::auth::dto::RegisterRequest,
        crate::auth::dto::LoginRequest,
        crate::auth::dto::RefreshTokenRequest,
        crate::auth::dto::TokenResponse,
        crate::auth::dto::UserResponse,
        crate::auth::dto::ForgotPasswordRequest,
        crate::auth::dto::ResetPasswordRequest,
        crate::auth::dto::PasswordResetResponse,
        crate::auth::dto::CsrfResponse,
    ))
)]
struct AuthDtoDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <AuthDtoDoc as utoipa::OpenApi>::openapi()
}
