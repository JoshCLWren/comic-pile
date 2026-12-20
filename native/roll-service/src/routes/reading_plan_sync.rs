//! Route registration for the `reading_plan_sync` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.merge(reading_plan_sync::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    crate::reading_plan_sync::ReadingPlanSyncApi::openapi()
        .merge_from(reading_plan_sync::contract_routes().into_openapi())
}

/// Same-path registration for the retained release-sync status surface.
/// Published from its documented handlers so the served route and contract stay
/// in one declaration (#7425).
pub(crate) fn same_path_openapi() -> utoipa::openapi::OpenApi {
    crate::reading_plan_sync::ReadingPlanSyncApi::openapi()
}

#[cfg(test)]
mod tests {
    use crate::reading_plan_sync::contract_routes;
    use serde_json::json;

    #[test]
    fn scheduled_release_sync_contract_keeps_the_canonical_bearer_gated_get() {
        let doc = serde_json::to_value(contract_routes().into_openapi()).unwrap();
        let paths = doc["paths"].as_object().unwrap();
        assert_eq!(paths.len(), 1, "no retired alias or manual sync endpoint");
        let path = paths["/api/v2/cron/release-sync"].as_object().unwrap();
        assert_eq!(path.len(), 1, "only GET is mounted");
        let operation = &path["get"];
        assert_eq!(operation["operationId"], "scheduled_release_sync_cron");
        assert_eq!(operation["security"], json!([{ "HTTPBearer": [] }]));
        assert!(operation["responses"]["200"].is_object());
        assert!(operation["responses"]["500"].is_object());
        assert!(operation["responses"]["401"].is_object());
        assert!(operation["responses"]["503"].is_object());
    }
}
