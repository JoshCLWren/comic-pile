//! Route registration for the `cbl_catalog` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #6761: the two issue-identity CBL catalog reads mount from their
    // annotated handlers, so the served routes and their contract are one
    // declaration.
    router.merge(cbl_catalog::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    utoipa::openapi::OpenApi::default()
}

/// Same-path registration for the retained v1 CBL catalog reads.
/// Published from their annotated handlers (#7425).
pub(crate) fn same_path_openapi() -> utoipa::openapi::OpenApi {
    cbl_catalog::contract_routes().into_openapi()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_reads_publish_from_their_served_handlers() {
        let doc = serde_json::to_value(cbl_catalog::contract_routes().into_openapi())
            .expect("contract json");
        let paths = doc["paths"].as_object().expect("paths");
        let mut found: Vec<&str> = paths.keys().map(String::as_str).collect();
        found.sort();
        assert_eq!(
            found,
            [
                "/api/v1/issue-identity/cbl-sources/browse",
                "/api/v1/issue-identity/cbl-sources/folders",
            ]
        );
        for (path, item) in paths {
            let operation = &item["get"];
            assert_eq!(
                operation["security"],
                serde_json::json!([{"HTTPBearer": []}]),
                "{path} security"
            );
            assert!(
                operation["responses"]["200"].is_object(),
                "{path} has no 200 response"
            );
        }
    }
}
