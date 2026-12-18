//! Route registration for the `reading_graph` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.merge(reading_graph::contract_routes().split_for_parts().0)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(),
    components(schemas(
        crate::frontier_audit::FrontierAuditReport,
        crate::frontier_audit::FrontierAuditFinding,
        crate::frontier_audit::AuditListMembership,
        crate::frontier_audit::AuditEvidenceEdge,
    ))
)]
struct FrontierAuditDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <FrontierAuditDoc as utoipa::OpenApi>::openapi()
        .merge_from(crate::reading_graph::contract_routes().into_openapi())
}
