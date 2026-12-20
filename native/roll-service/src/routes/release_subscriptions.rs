//! Route registration for the canonical Reading List release subscriptions.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry delegates `/api/*` requests directly
//! to the inner router built from `mount_all` (#6754); there is no second
//! ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.merge(release_subscriptions::contract_routes().split_for_parts().0)
}

/// Documented operations owned by this family. The domain module annotates
/// the served handlers and this family publishes exactly those declarations.
pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    release_subscriptions::contract_routes().into_openapi()
}

#[cfg(test)]
mod tests {
    use crate::release_subscriptions;
    use serde_json::json;

    #[test]
    fn release_subscription_contract_publishes_only_the_served_operations() {
        let contract = release_subscriptions::contract_routes().into_openapi();
        let doc = serde_json::to_value(contract).unwrap();
        let paths = doc["paths"].as_object().unwrap();
        assert_eq!(paths.len(), 6);

        // Reading List release sources are documented from the real handlers,
        // once: the family no longer has separate documentation-only paths.
        let sources = paths["/api/v2/releases/sources"].as_object().unwrap();
        assert_eq!(sources.len(), 2);
        assert_eq!(sources["get"]["operationId"], "release_subscriptions_list");
        assert_eq!(
            sources["get"]["parameters"],
            json!([{
                "in": "query",
                "name": "list_id",
                "required": true,
                "schema": { "format": "int32", "type": "integer" }
            }])
        );
        assert_eq!(sources["post"]["operationId"], "release_subscriptions_create");
        assert_eq!(
            sources["post"]["requestBody"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ReleaseSourceCreateRequest"
        );
        let source = paths["/api/v2/releases/sources/{source_id}"]
            .as_object()
            .unwrap();
        assert_eq!(source.len(), 2);
        assert_eq!(source["patch"]["operationId"], "release_subscriptions_update");
        assert_eq!(source["delete"]["operationId"], "release_subscriptions_delete");
        assert_eq!(
            source["delete"]["responses"]["204"]["description"],
            "Release source deleted"
        );
        let candidates = paths["/api/v2/releases/sources/candidates"]
            .as_object()
            .unwrap();
        assert_eq!(
            candidates["get"]["operationId"],
            "release_subscriptions_candidates"
        );

        let follow = paths["/api/v2/threads/{thread_id}/release-follow"]
            .as_object()
            .unwrap();
        for method in ["get", "put", "delete"] {
            assert_eq!(follow[method]["security"], json!([{ "HTTPBearer": [] }]));
        }

        let run = &paths["/api/v2/releases/sync/runs"]["post"];
        let status = &paths["/api/v2/releases/sync/status"]["get"];
        assert_eq!(run["operationId"], "release_sync");
        assert_eq!(status["operationId"], "release_sync_status");
        assert_eq!(
            run["requestBody"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/SyncRequest"
        );
        assert_eq!(
            run["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/SyncResponse"
        );
        assert_eq!(
            status["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/SyncStatusResponse"
        );
        for operation in [run, status] {
            assert_eq!(operation["security"], json!([{ "HTTPBearer": [] }]));
            assert!(operation["responses"]["401"].is_object());
        }
    }
}
