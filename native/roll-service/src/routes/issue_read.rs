//! Route registration for the `issue_read` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // Also serves `GET /api/v2/threads/{thread_id}/issues`; the create on that
    // path is registered by the `issue_mutation` family (#6757).
    router.merge(issue_read::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6960): the handlers own their documentation,
    // so this family registers the same contract it mounts.
    crate::issue_read::contract_routes().into_openapi()
}
