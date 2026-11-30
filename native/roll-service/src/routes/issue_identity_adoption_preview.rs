//! Route registration for the `issue_identity_adoption_preview` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.route(
        "/api/v1/issue-identity/cbl/{list_id}/adoption-preview",
        get(issue_identity_adoption_preview::api_cbl_adoption_preview_handler),
    )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route(
        "/api/v1/issue-identity/cbl/{list_id}/adoption-preview",
        get(native_dispatch.clone()),
    )
}
