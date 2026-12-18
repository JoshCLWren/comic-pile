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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_graph_operations_are_registered_from_their_handlers() {
        let doc = serde_json::to_value(crate::reading_graph::contract_routes().into_openapi())
            .unwrap();
        let mut operations = Vec::new();
        for (path, item) in doc["paths"].as_object().unwrap() {
            for (method, operation) in item.as_object().unwrap() {
                assert_eq!(operation["tags"][0], "reading-graph", "{method} {path}");
                assert!(operation["security"][0].get("HTTPBearer").is_some());
                operations.push(format!(
                    "{method} {path} {}",
                    operation["operationId"].as_str().unwrap()
                ));
            }
        }
        operations.sort();
        assert_eq!(
            operations,
            [
                "get /api/v2/reading-graph reading_graph",
                "post /api/v2/reading-graph/repairs reading_graph_repair",
            ]
        );
    }
}
