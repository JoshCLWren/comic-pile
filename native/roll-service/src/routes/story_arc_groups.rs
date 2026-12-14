//! Route registration for the `story_arc_groups` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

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

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        // #5960: story-arc grouping and the explicit reviewed List creation.
        .route("/api/v2/storyArcGroups", get(native_dispatch.clone()))
        .route(
            "/api/v2/storyArcGroups:createReadingList",
            post(native_dispatch.clone()),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let doc = crate::story_arc_groups::StoryArcGroupsApi::openapi();
    doc
}
