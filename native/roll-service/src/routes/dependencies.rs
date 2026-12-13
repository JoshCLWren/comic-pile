//! Route registration for the `dependencies` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/dependencies/",
            post(dependencies::create_dependency),
        )
        .route(
            "/api/v2/dependencies/{dependency_id}",
            delete(dependencies::delete_dependency),
        )
        .route(
            "/api/v2/threads/{thread_id}/dependencies",
            get(dependencies::get_thread_dependencies),
        )
}
