//! Route registration for the `auth` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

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

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/auth/register", post(native_dispatch.clone()))
        .route("/api/v2/auth/login", post(native_dispatch.clone()))
        .route("/api/v2/auth/refresh", post(native_dispatch.clone()))
        .route("/api/v2/auth/logout", post(native_dispatch.clone()))
        .route("/api/v2/auth/csrf", get(native_dispatch.clone()))
        .route("/api/v2/auth/me", get(native_dispatch.clone()))
        .route(
            "/api/v2/auth/forgot-password",
            post(native_dispatch.clone()),
        )
        .route("/api/v2/auth/reset-password", post(native_dispatch.clone()))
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
