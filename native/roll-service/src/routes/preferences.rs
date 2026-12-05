//! Route registration for the `preferences` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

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
        .route(
            "/api/v2/users/me/tasteSignals/{signal_id}",
            patch(preferences::taste_signals_v2::patch_taste_signal_v2),
        )
        .route(
            "/api/v1/users/me/taste-signals",
            get(preferences::list_taste_signals),
        )
        .route(
            "/api/v1/users/me/taste-signals/{signal_type}/{external_key}/verdict",
            put(preferences::set_taste_signal_verdict),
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
        .route(
            "/api/v2/users/me/tasteSignals/{signal_id}",
            patch(native_dispatch.clone()),
        )
        .route(
            "/api/v1/users/me/taste-signals",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v1/users/me/taste-signals/{signal_type}/{external_key}/verdict",
            put(native_dispatch.clone()),
        )
}
