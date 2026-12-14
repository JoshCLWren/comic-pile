//! Route registration for the `thread_issues` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.route(
        "/api/v2/threads/{thread_id}/creatorCredits",
        get(thread_issues::list_thread_creator_credits),
    )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route(
        "/api/v2/threads/{thread_id}/creatorCredits",
        get(native_dispatch.clone()),
    )
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::thread_issues::creator_credits_documentation,),
    components(schemas(
        crate::thread_issues::CreatorCredit,
        crate::thread_issues::IssueCreatorsEntry,
        crate::thread_issues::ThreadCreatorCreditsResponse,
    ))
)]
struct ThreadIssuesDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <ThreadIssuesDoc as utoipa::OpenApi>::openapi()
}
