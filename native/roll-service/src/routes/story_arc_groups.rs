//! Route registration for the `story_arc_groups` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #5960: story arcs are provider evidence, not a reading order. The
    // create operation is an explicit, reviewed Reading List write.
    router.merge(story_arc_groups::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    crate::story_arc_groups::contract_routes().into_openapi()
}
