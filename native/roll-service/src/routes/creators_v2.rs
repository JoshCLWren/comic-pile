//! Route registration for the `creators_v2` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #5958: the three v1 creator aliases are retired; the v2 creator
    // resource family is the only live surface. Every creators operation but
    // the showcase is registered from its handler (#6763).
    router
        .merge(creators_v2::contract_routes().split_for_parts().0)
        .route(
            "/api/v2/creators/showcase",
            get(creators_v2::showcase::get_showcase),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::creators_v2::showcase::showcase_documentation,),
    components(schemas(
        crate::creators_v2::showcase::CreatorShowcaseFallback,
        crate::creators_v2::showcase::CreatorShowcaseIssue,
        crate::creators_v2::showcase::CreatorShowcaseResponse,
        crate::creators_v2::showcase::CreatorShowcaseScene,
    ))
)]
struct CreatorsV2ShowcaseDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6763): every creators operation but the
    // showcase registers from its handler; the showcase keeps its
    // documentation operation and schemas.
    let mut doc = crate::creators_v2::contract_routes().into_openapi();
    doc = doc.merge_from(<CreatorsV2ShowcaseDoc as utoipa::OpenApi>::openapi());
    doc
}
