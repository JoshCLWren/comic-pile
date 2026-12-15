//! Route registration for the `thread_issues` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.merge(thread_issues::contract_routes().split_for_parts().0)
}

#[derive(utoipa::OpenApi)]
#[openapi(components(schemas(
    crate::thread_issues::CreatorCredit,
    crate::thread_issues::IssueCreatorsEntry,
    crate::thread_issues::ThreadCreatorCreditsResponse,
)))]
struct ThreadIssuesDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = <ThreadIssuesDoc as utoipa::OpenApi>::openapi();
    doc = doc.merge_from(crate::thread_issues::contract_routes().into_openapi());
    doc
}
