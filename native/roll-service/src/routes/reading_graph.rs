//! Route registration for the `reading_graph` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route("/api/v2/reading-graph", get(reading_graph::reading_graph))
        .route("/api/v2/reading-graph/repairs", post(reading_graph::repair))
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/reading-graph", get(native_dispatch.clone()))
        .route(
            "/api/v2/reading-graph/repairs",
            post(native_dispatch.clone()),
        )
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

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::reading_graph::reading_graph_documentation,
        crate::reading_graph::repair_documentation,
    ),
    components(schemas(
        crate::reading_graph::ReadingGraphIssue,
        crate::reading_graph::ReadingGraphEdge,
        crate::reading_graph::ReadingGraphCycle,
        crate::reading_graph::ReadingGraphList,
        crate::reading_graph::ReadingGraphThread,
        crate::reading_graph::ReadingGraphRepairOption,
        crate::reading_graph::ReadingGraphResponse,
        crate::reading_graph::ReadingGraphRepairRequest,
        crate::reading_graph::ReadingGraphRepairResponse,
    ))
)]
struct ReadingGraphDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = <FrontierAuditDoc as utoipa::OpenApi>::openapi();
    doc = doc.merge_from(<ReadingGraphDoc as utoipa::OpenApi>::openapi());
    doc
}
