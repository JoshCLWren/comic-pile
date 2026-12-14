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
        .merge(issue_on_sale_date::contract_routes().split_for_parts().0)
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

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = crate::issue_service::IssueApi::openapi();
    doc = doc.merge_from(crate::issue_on_sale_date::contract_routes().into_openapi());
    doc
}
