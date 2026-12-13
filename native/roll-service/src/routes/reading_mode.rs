//! Route registration for the `reading_mode` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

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
