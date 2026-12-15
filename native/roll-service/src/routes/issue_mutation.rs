//! Route registration for the `issue_mutation` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #6742: destructive issue delete is retired (it erased the issue with its
    // position in every plan), so `DELETE /api/v2/issues/{issue_id}` is not
    // registered and the router answers 405 before any writer runs.
    router.merge(issue_mutation::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract: the handlers own their documentation,
    // so this family registers the same contract it mounts.
    crate::issue_mutation::contract_routes().into_openapi()
}
