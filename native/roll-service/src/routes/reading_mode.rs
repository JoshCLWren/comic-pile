//! Route registration for the `reading_mode` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route("/api/v2/reading-mode", get(reading_mode::get_reading_mode))
        .route("/api/v2/reading-mode", put(reading_mode::set_reading_mode))
        .route(
            "/api/v2/reading-mode/suggestion-dismissals",
            post(reading_mode::dismiss_reading_mode_suggestion),
        )
        .route(
            "/api/v2/reading-mode/suggestions",
            post(reading_mode::suggest_reading_mode),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/reading-mode", get(native_dispatch.clone()))
        .route("/api/v2/reading-mode", put(native_dispatch.clone()))
        .route(
            "/api/v2/reading-mode/suggestion-dismissals",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-mode/suggestions",
            post(native_dispatch.clone()),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(
    crate::reading_mode::get_reading_mode_documentation,
    crate::reading_mode::set_reading_mode_documentation,
    crate::reading_mode::dismiss_reading_mode_suggestion_documentation,
    crate::reading_mode::suggest_reading_mode_documentation,
))]
struct ReadingModeDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <ReadingModeDoc as utoipa::OpenApi>::openapi()
}
