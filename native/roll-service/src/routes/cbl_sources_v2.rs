//! Route registration for the canonical `cbl_sources_v2` family (#5712, #6503, #6504).
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #6760: the source reads and compare mount from their annotated
        // handlers so the served routes and the published contract are one
        // declaration.
        .merge(cbl_sources_v2::contract_routes().split_for_parts().0)
        // #6504: the two colon actions share the `{source_id}` dispatcher.
        .route(
            "/api/v2/cblSources/{source_id}",
            post(cbl_sources_v2::post_cbl_source_action),
        )
        // #6760: the adoption preview is mounted from its annotated handler so
        // the served route and the published contract are one declaration.
        .merge(
            issue_identity_adoption_preview::contract_routes()
                .split_for_parts()
                .0,
        )
        // #6946: the caller's existing Reading Lists related to one source.
        .merge(
            cbl_source_relationships::contract_routes()
                .split_for_parts()
                .0,
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    cbl_sources_v2::contract_routes()
        .into_openapi()
        .merge_from(crate::cbl_sources_v2::openapi::CblSourcesApi::openapi())
        // #6760: the adoption preview contract is published from its handler.
        .merge_from(issue_identity_adoption_preview::contract_routes().into_openapi())
        // #6946: the mounted CBL-source Reading List relationship contract.
        .merge_from(cbl_source_relationships::contract_routes().into_openapi())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_reads_and_compare_publish_from_their_served_handlers() {
        let doc = serde_json::to_value(cbl_sources_v2::contract_routes().into_openapi())
            .expect("contract json");
        let paths = doc["paths"].as_object().expect("paths");
        assert_eq!(
            paths.keys().map(String::as_str).collect::<Vec<_>>(),
            [
                "/api/v2/cblOccurrences",
                "/api/v2/cblSources",
                "/api/v2/cblSources/{source_id}",
                "/api/v2/cblSources:compare",
            ]
        );
        for (path, item) in paths {
            for method in ["get", "post"] {
                let Some(operation) = item.get(method) else {
                    continue;
                };
                // #7518: the shared catalog reads are public; compare stays
                // tied to the reader's own lists.
                if method == "get" {
                    assert!(operation.get("security").is_none(), "{path} is public");
                } else {
                    assert_eq!(
                        operation["security"],
                        serde_json::json!([{"HTTPBearer": []}]),
                        "{method} {path} security"
                    );
                }
                assert!(
                    operation["responses"]["200"].is_object(),
                    "{method} {path} has no 200 response"
                );
            }
        }
        let compare = &paths["/api/v2/cblSources:compare"]["post"];
        assert_eq!(compare["operationId"], "compare_cbl_sources");
        assert_eq!(
            compare["requestBody"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/CblSourceComparisonRequest"
        );
        assert_eq!(
            compare["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/CblSourceComparisonResponse"
        );
        let list = &paths["/api/v2/cblSources"]["get"];
        assert_eq!(list["operationId"], "list_cbl_sources");
        assert_eq!(
            list["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ListCblSourcesResponse"
        );
        let occurrences = &paths["/api/v2/cblOccurrences"]["get"];
        assert_eq!(occurrences["operationId"], "list_cbl_occurrences");
        let get = &paths["/api/v2/cblSources/{source_id}"]["get"];
        assert_eq!(get["operationId"], "get_cbl_source");
    }
}
