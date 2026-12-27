//! Route registration for the `cbl_catalog` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #6766: the v1 CBL catalog browse/folders reads are retired. Their v2
    // replacements live under /api/v2/cblSources (and related v2 CBL routes),
    // so this family no longer mounts the legacy v1 handlers.
    let _ = cbl_catalog::contract_routes;
    router
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    utoipa::openapi::OpenApi::default()
}

/// The v1 CBL catalog reads are retired (#6766); no same-path contract is
/// published. Canonical CBL discovery is documented under the v2 routes.
pub(crate) fn same_path_openapi() -> utoipa::openapi::OpenApi {
    utoipa::openapi::OpenApi::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_cbl_catalog_reads_are_not_published() {
        let doc = serde_json::to_value(same_path_openapi()).expect("contract json");
        let paths = doc["paths"].as_object().expect("paths");
        for path in [
            "/api/v1/issue-identity/cbl-sources/browse",
            "/api/v1/issue-identity/cbl-sources/folders",
        ] {
            assert!(
                !paths.contains_key(path),
                "retired v1 CBL catalog read {path} must not be published"
            );
        }
    }
}
