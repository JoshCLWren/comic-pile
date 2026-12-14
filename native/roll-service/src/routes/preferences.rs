//! Route registration for the `preferences` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/users/me/preferences",
            get(preferences::get_user_preferences),
        )
        .route(
            "/api/v2/users/me/preferences",
            patch(preferences::patch_user_preferences),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/users/me/preferences", get(native_dispatch.clone()))
        .route(
            "/api/v2/users/me/preferences",
            patch(native_dispatch.clone()),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(
    crate::preferences::get_user_preferences_documentation,
    crate::preferences::patch_user_preferences_documentation,
))]
struct PreferencesDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <PreferencesDoc as utoipa::OpenApi>::openapi()
}
