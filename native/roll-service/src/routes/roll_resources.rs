//! Route registration for the `roll_resources` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route("/api/v2/roll/die-state", get(roll_resources::die_state))
        .route(
            "/api/v2/roll/eligible-issue-ids",
            get(roll_resources::eligible_issue_ids),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/roll/die-state", get(native_dispatch.clone()))
        .route(
            "/api/v2/roll/eligible-issue-ids",
            get(native_dispatch.clone()),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::roll_resources::die_state_documentation,
        crate::roll_resources::eligible_issue_ids_documentation,
    ),
    components(schemas(
        crate::roll_resources::RollDieStateResponse,
        crate::roll_resources::RollLastRoll,
        crate::roll_resources::RollEligibleIssueIdsResponse,
    ))
)]
struct RollResourcesDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <RollResourcesDoc as utoipa::OpenApi>::openapi()
}
