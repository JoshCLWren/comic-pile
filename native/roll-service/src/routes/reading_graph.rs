//! Route registration for the `reading_graph` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route("/api/v2/reading-graph", get(reading_graph::reading_graph))
        .route("/api/v2/reading-graph/repairs", post(reading_graph::repair))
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
