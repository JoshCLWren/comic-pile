//! Route registration for the `issue_handler` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/issues/{issue_id}",
            patch(issue_handler::read_rate_issue),
        )
        .route("/api/v2/issues/cards", post(issue_handler::issue_cards))
        .merge(issue_on_sale_date::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    use utoipa::OpenApi;
    let mut doc = crate::issue_service::IssueApi::openapi();
    doc = doc.merge_from(crate::issue_on_sale_date::contract_routes().into_openapi());
    doc
}
