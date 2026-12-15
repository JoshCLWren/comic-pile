//! Route registration for the `story_arc_groups` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5960: story arcs are provider evidence, not a reading order. The
        // create operation is an explicit, reviewed Reading List write.
        .route(
            "/api/v2/storyArcGroups",
            get(story_arc_groups::list_story_arc_groups),
        )
        .route(
            "/api/v2/storyArcGroups:createReadingList",
            post(story_arc_groups::create_reading_list_from_story_arc),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    use utoipa::OpenApi;
    crate::story_arc_groups::StoryArcGroupsApi::openapi()
}
