//! Route registration for the reader-owned Roll tag-filter resource.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.
use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.route(
        "/api/v2/roll/tagFilters",
        get(roll_tag_filters::get_tag_filters).patch(roll_tag_filters::patch_tag_filters),
    )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route(
        "/api/v2/roll/tagFilters",
        get(native_dispatch.clone()).patch(native_dispatch),
    )
}
