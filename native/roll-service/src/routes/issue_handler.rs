//! Route registration for the `issue_handler` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/issues/{issue_id}",
            patch(issue_handler::read_rate_issue),
        )
        .route("/api/v2/issues/cards", post(issue_handler::issue_cards))
        .route(
            "/api/v2/issues/{issue_id}/onSaleDate",
            patch(issue_on_sale_date::patch_on_sale_date),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/issues/cards", post(native_dispatch.clone()))
        .route(
            "/api/v2/issues/{issue_id}/onSaleDate",
            patch(native_dispatch.clone()),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::issue_on_sale_date::patch_on_sale_date_documentation,),
    components(schemas(
        crate::issue_on_sale_date::IssueOnSaleDateRequest,
        crate::issue_on_sale_date::IssueOnSaleDateResponse,
    ))
)]
struct IssueOnSaleDateDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = crate::issue_service::IssueApi::openapi();
    doc = doc.merge_from(<IssueOnSaleDateDoc as utoipa::OpenApi>::openapi());
    doc
}
