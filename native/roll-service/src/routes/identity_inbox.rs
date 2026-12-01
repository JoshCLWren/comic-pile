//! Route registration for the `identity_inbox` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route("/api/v2/identity-inbox", get(identity_inbox::list_inbox))
        .route(
            "/api/v2/identity-inbox/issue-matches",
            get(identity_inbox::search_issues),
        )
        .route(
            "/api/v2/identity-inbox/{mapping_id}",
            get(identity_inbox::get_inbox_item),
        )
        .route(
            "/api/v2/identity-inbox/{mapping_id}/confirmations",
            post(identity_inbox::confirm),
        )
        .route(
            "/api/v2/identity-inbox/{mapping_id}/deferrals",
            post(identity_inbox::defer),
        )
        .route(
            "/api/v2/identity-inbox/{mapping_id}/rejections",
            post(identity_inbox::reject),
        )
        .route(
            "/api/v2/identity-inbox/{mapping_id}/skips",
            post(identity_inbox::skip),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/identity-inbox", get(native_dispatch.clone()))
        .route(
            "/api/v2/identity-inbox/issue-matches",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/identity-inbox/{mapping_id}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/identity-inbox/{mapping_id}/confirmations",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/identity-inbox/{mapping_id}/deferrals",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/identity-inbox/{mapping_id}/rejections",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/identity-inbox/{mapping_id}/skips",
            post(native_dispatch.clone()),
        )
}
