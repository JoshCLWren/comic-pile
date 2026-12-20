//! Route registration for the canonical Reading List release subscriptions.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry delegates `/api/*` requests directly
//! to the inner router built from `mount_all` (#6754); there is no second
//! ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/releases/sources",
            get(release_subscriptions::list_release_sources),
        )
        .route(
            "/api/v2/releases/sources",
            post(release_subscriptions::create_release_source),
        )
        .route(
            "/api/v2/releases/sources/candidates",
            get(release_subscriptions::list_release_candidates),
        )
        .route(
            "/api/v2/releases/sources/{source_id}",
            patch(release_subscriptions::update_release_source),
        )
        .route(
            "/api/v2/releases/sources/{source_id}",
            delete(release_subscriptions::delete_release_source),
        )
        .merge(release_subscriptions::contract_routes().split_for_parts().0)
}

/// Documented operations owned by this family. The domain module owns the
/// `utoipa` declarations; the family only decides that they are published.
pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <release_subscriptions::ReleaseSubscriptionsApi as utoipa::OpenApi>::openapi()
        .merge_from(release_subscriptions::contract_routes().into_openapi())
}

#[cfg(test)]
mod tests {
    use crate::release_subscriptions;
    use serde_json::json;

    #[test]
    fn reader_sync_contract_only_mounts_the_authenticated_manual_operations() {
        let contract = release_subscriptions::contract_routes().into_openapi();
        let doc = serde_json::to_value(contract).unwrap();
        let paths = doc["paths"].as_object().unwrap();
        assert_eq!(paths.len(), 3);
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
