//! Canonical OpenAPI contract for every native operation that is routed in
//! production under `/api/v2`.
//!
//! This module owns only the contract metadata and merge root. Each route
//! family (and the domain modules it owns) self-registers its operations and
//! schemas via `routes::openapi_all()` (derived from `src/routes/` by
//! `build.rs`), so adding or changing an API slice touches only that slice's
//! own file — no central path/schema/merge list.
//!
//! The artifact `native/contracts/v2-runtime.openapi.json` is generated from this module and is not committed (see `native/contracts/README.md`); `scripts/export_openapi_schema.mjs` merges this runtime contract into the single generated frontend client.

use utoipa::OpenApi;

#[derive(utoipa::OpenApi)]
#[openapi(
    info(
        title = "ComicPile native Roll v2 API",
        version = "2.0.0",
        description = "Generated contract for operations served by the native Rust router."
    ),
    modifiers(&NativeSecurityAddon)
)]
struct BaseApi;

struct NativeSecurityAddon;

impl utoipa::Modify for NativeSecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "HTTPBearer",
                utoipa::openapi::security::SecurityScheme::Http(
                    utoipa::openapi::security::Http::new(
                        utoipa::openapi::security::HttpAuthScheme::Bearer,
                    ),
                ),
            );
        }
    }
}

/// Merge every native v2 domain document into one canonical contract.
///
/// The base contributes info/security; each family contributes its own
/// paths/schemas (discovered automatically from `src/routes/`).
pub fn canonical_openapi() -> utoipa::openapi::OpenApi {
    BaseApi::openapi().merge_from(crate::routes::openapi_all())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn document() -> Value {
        serde_json::to_value(canonical_openapi()).expect("canonical OpenAPI document")
    }

    /// Insert every literal path registered with `.route("…", …)` in a
    /// route family source. Test-only URI strings are not `.route(`
    /// registrations, so they never enter the mounted set.
    fn collect_route_literals(
        src: &str,
        in_routes: bool,
        mounted: &mut std::collections::BTreeSet<String>,
    ) {
        if !in_routes {
            return;
        }
        let mut rest = src;
        while let Some(start) = rest.find(".route(") {
            let after = rest[start + ".route(".len()..].trim_start();
            if let Some(literal) = after.strip_prefix('"') {
                if let Some(end) = literal.find('"') {
                    let path = &literal[..end];
                    if path.starts_with("/api/v2/")
                        && !path
                            .split('/')
                            .any(|seg| seg.chars().all(|c| c.is_ascii_digit()) && !seg.is_empty())
                    {
                        mounted.insert(path.to_string());
                    }
                }
            }
            rest = &rest[start + ".route(".len()..];
        }
    }

    /// Insert every `/api/v2/…` literal written as a utoipa
    /// `path = "…"` annotation value anywhere under `src/`. These are
    /// the mounts spliced in through `contract_routes()`; requiring
    /// the `path =` prefix keeps test URI strings and prose mentions
    /// out of the mounted set.
    fn collect_annotation_paths(src: &str, mounted: &mut std::collections::BTreeSet<String>) {
        let mut rest = src;
        while let Some(start) = rest.find("\"/api/v2/") {
            let before = rest[..start].trim_end();
            if let Some(before_eq) = before.strip_suffix('=').map(str::trim_end) {
                if before_eq.ends_with("path") {
                    let after = &rest[start + 1..];
                    if let Some(end) = after.find('"') {
                        mounted.insert(after[..end].to_string());
                    }
                }
            }
            rest = &rest[start + 1..];
        }
    }

    /// Omitting `source` selects the strict direct-removal contract, so the
    /// published v2 Create schema must not require provenance (#5704).
    /// Guard: openapi registration must stay per-area/self-registered.
    /// A slice adds/changes only its own module; this central file must not
    /// become a merge/registration list again.
    #[test]
    fn openapi_registration_is_not_centralized() {
        let openapi_rs = include_str!("openapi.rs");
        // No per-slice registration list: central file delegates to routes.
        assert!(
            openapi_rs.contains("routes::openapi_all()"),
            "central file must delegate to routes::openapi_all()"
        );
        let bad = ["struct Native", "SurfaceApi"].concat();
        assert!(!openapi_rs.contains(&bad), "central list must be deleted");
        // No per-slice documentation handler names listed centrally.
        let per_slice = openapi_rs.lines().any(|l| {
            let s = l.trim();
            !s.starts_with("//")
                && !s.contains("per_slice")
                && s.contains("::")
                && s.contains("_documentation")
        });
        assert!(
            !per_slice,
            "central openapi.rs must not list per-slice documentation handlers"
        );

        // Exemptions are declared by the family that owns the handler, never
        // here: a central skip list would recreate the shared file this PR
        // removes, only for exclusions instead of registrations.
        let exempt = crate::routes::undocumented_v2_paths_all();
        assert!(
            !exempt.is_empty(),
            "expected co-located exemptions for pre-existing undocumented mounts"
        );
        let derived_exemptions = ["undocumented_v2_paths", "_all()"].concat();
        assert!(
            openapi_rs.contains(&derived_exemptions),
            "the mounted-route guard must derive exemptions from route families"
        );
        let central_list = ["allowed_", "undocumented"].concat();
        assert!(
            !openapi_rs.contains(&central_list),
            "central exemption list must stay deleted"
        );
        for line in openapi_rs.lines() {
            let entry = line.trim();
            for path in &exempt {
                assert!(
                    entry != format!("\"{path}\","),
                    "central openapi.rs must not list exemption {path}; \
                     declare it in the owning route family"
                );
            }
        }

        let routes_mod = include_str!("routes/mod.rs");
        assert!(
            !routes_mod.contains("mod activity;"),
            "routes/mod.rs must not hand-list family modules"
        );
        assert!(
            routes_mod.contains("include!("),
            "routes/mod.rs must derive registration via build.rs"
        );

        // Independence proof: two independent families contribute operations and
        // neither is registered in this central file.
        let doc = document();
        let paths = doc["paths"].as_object().expect("paths object");
        assert!(
            paths.contains_key("/api/v2/activity"),
            "activity family registered"
        );
        assert!(
            paths.contains_key("/api/v2/roll/offer"),
            "roll offer family registered"
        );
        let queue_family = include_str!("routes/queue.rs");
        let activity_family = include_str!("routes/activity.rs");
        assert!(
            queue_family.contains("fn openapi()"),
            "queue owns its openapi registration"
        );
        assert!(
            activity_family.contains("fn openapi()"),
            "activity owns its openapi registration"
        );
    }

    /// Guard: every registered v2 operation path must have a route mount, and no
    /// mounted v2 route path may be missing from the canonical OpenAPI document.
    /// Custom-method paths (`:name`) are accepted when their base resource path is mounted.
    #[test]
    fn registered_operations_match_mounted_routes() {
        use std::collections::BTreeSet;
        let doc = document();
        let openapi_paths: BTreeSet<String> = doc["paths"]
            .as_object()
            .expect("paths")
            .keys()
            .filter(|p| p.starts_with("/api/v2/"))
            .cloned()
            .collect();

        // Operations published by the retained same-path contract instead of
        // the canonical v2 document (for example a family that keeps its
        // pre-cutover wire contract and therefore contributes nothing here).
        // They are registered, just not as native-v2 operations, so they
        // satisfy the mounted-without-registration check below. This is
        // derived from the contracts, not a hand-maintained skip list.
        let same_path_doc = serde_json::to_value(crate::same_path_openapi::same_path_openapi())
            .expect("same-path OpenAPI document");
        let same_path_only: BTreeSet<String> = same_path_doc["paths"]
            .as_object()
            .expect("same-path paths")
            .keys()
            .filter(|p| p.starts_with("/api/v2/") && !openapi_paths.contains(*p))
            .cloned()
            .collect();

        // Collect mounted /api/v2 paths from the two registration shapes
        // the single router (#6754) actually uses: literal `.route("…")`
        // mounts in route family sources, and `#[utoipa::path(...)]`
        // annotations on the handlers spliced in via
        // `contract_routes()` (whose path literals live in the handler
        // modules, not in `src/routes/`). This mirrors the derivation in
        // `tests/support/route_registry.rs` without needing a database.
        let mut mounted: BTreeSet<String> = BTreeSet::new();
        let src_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![src_root.clone()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("src dir") {
                let entry = entry.expect("entry");
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().is_none_or(|ext| ext != "rs") {
                    continue;
                }
                let src = std::fs::read_to_string(&path).expect("read source");
                let in_routes = path.parent().is_some_and(|p| p == src_root.join("routes"));
                collect_route_literals(&src, in_routes, &mut mounted);
                collect_annotation_paths(&src, &mut mounted);
            }
        }

        // Every registered v2 path must be mounted (or be a custom method on a mounted base/wildcard).
        let unmounted: Vec<_> = openapi_paths
            .iter()
            .filter(|p| {
                if mounted.contains(*p) {
                    return false;
                }
                if let Some((base, _)) = p.rsplit_once(':') {
                    if mounted.contains(base) {
                        return false;
                    }
                    // wildcard custom-method dispatch (e.g. /api/v2/continuityPlans/{*custom_method})
                    if mounted.iter().any(|m| {
                        m.contains("{*custom_method}")
                            && p.starts_with(&m.replace("{*custom_method}", ""))
                    }) {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect();
        assert!(
            unmounted.is_empty(),
            "registered in OpenAPI but not mounted: {unmounted:?}"
        );

        // Every mounted v2 path must be registered (handler without registration).
        // A family that intentionally keeps a mounted operation out of the
        // canonical v2 contract declares that exception in its own module as
        // `undocumented_v2_paths`; `build.rs` aggregates those declarations.
        // There is no central skip list to edit, so a slice exempts or
        // unexempts an operation by changing only its own file. Wildcard
        // dispatch mounts are covered by their concrete operations.
        let exempt: BTreeSet<&str> = crate::routes::undocumented_v2_paths_all();
        let unregistered: BTreeSet<String> = mounted
            .difference(&openapi_paths)
            .filter(|p| !same_path_only.contains(p.as_str()))
            .filter(|p| !p.contains("{*"))
            .cloned()
            .collect();
        let missing: Vec<_> = unregistered
            .iter()
            .filter(|p| !exempt.contains(p.as_str()))
            .cloned()
            .collect();
        assert!(
            missing.is_empty(),
            "mounted but missing OpenAPI registration (if intentional, declare \
             a co-located `undocumented_v2_paths` exemption in the owning route \
             family): {missing:?}"
        );
        let stale: Vec<_> = exempt
            .iter()
            .filter(|p| !unregistered.contains(**p))
            .copied()
            .collect();
        assert!(
            stale.is_empty(),
            "co-located v2 exemption no longer covers an unregistered mount \
             (remove it from the owning route family): {stale:?}"
        );
    }

    #[test]
    fn bulk_exclusion_source_is_optional_in_v2_contract() {
        let doc = document();
        let operation = &doc["paths"]["/api/v2/queue-exclusions"]["post"];
        assert_eq!(operation["operationId"], "bulk_exclude");
        assert_eq!(
            operation["requestBody"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/BulkQueueExclusionRequest"
        );
        let schema = &doc["components"]["schemas"]["BulkQueueExclusionRequest"];
        let required = schema["required"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        assert!(
            !required.iter().any(|field| field == "source"),
            "source must be optional: {schema:?}"
        );
        assert!(schema["properties"]["source"].is_object());
        assert!(doc["components"]["schemas"]["QueueExclusionSource"].is_object());
    }

    /// The advisory duplicate check is a v2 AIP-136 collection custom method
    /// (#5705). It must be published with its own operation identity and DTOs,
    /// separate from both the `GET /api/v2/threads` list/filter contract
    /// (AIP-132) and the standard AIP-133 Create on the same collection (#5702).
    #[test]
    fn check_duplicates_custom_method_is_in_v2_contract() {
        let doc = document();
        let operation = &doc["paths"]["/api/v2/threads:checkDuplicates"]["post"];
        assert_eq!(operation["operationId"], "check_duplicates");
        assert_eq!(
            operation["requestBody"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/CheckDuplicatesRequest"
        );
        assert_eq!(
            operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/CheckDuplicatesResponse"
        );
        for schema in ["CheckDuplicatesRequest", "CheckDuplicatesResponse"] {
            assert!(
                doc["components"]["schemas"][schema].is_object(),
                "missing {schema} in v2 contract"
            );
        }
        // The collection read keeps its AIP-132 search/filter parameters, and
        // the collection POST remains the standard Create — neither is
        // overloaded with the advisory custom method.
        let collection = &doc["paths"]["/api/v2/threads"];
        assert!(collection["get"].is_object());
        assert!(collection["get"]["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "search" && p["in"] == "query"));
        assert_eq!(collection["post"]["operationId"], "create_thread_v2");
        assert_eq!(
            collection["post"]["requestBody"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ThreadCreateRequest"
        );
    }

    /// #5716: the canonical preview is an AIP-136 stateless collection custom
    /// method on the lowerCamelCase `seriesMappings` collection. It must not be
    /// published as a v1 same-path operation in the v2 contract, and it must
    /// share its DTOs with the retained commit so the idempotency token stays
    /// intelligible end to end.
    #[test]
    fn series_mappings_preview_custom_method_is_in_v2_contract() {
        let doc = document();
        let operation = &doc["paths"]["/api/v2/seriesMappings:preview"]["post"];
        assert_eq!(operation["operationId"], "preview_series_mappings");
        assert_eq!(
            operation["requestBody"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/SeriesMappingPreviewRequest"
        );
        assert_eq!(
            operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/SeriesMappingPreviewResponse"
        );
        for schema in [
            "SeriesMappingPreviewRequest",
            "SeriesMappingPreviewResponse",
            "SeriesMappingPreviewRow",
            "SeriesMappingPreviewScope",
            "SeriesMappingPreviewCounts",
            "SeriesMappingPreviewProviderSeries",
        ] {
            assert!(
                doc["components"]["schemas"][schema].is_object(),
                "missing {schema} in v2 contract"
            );
        }
        assert!(
            doc["paths"]["/api/v1/catalog/series-mappings/preview"].is_null(),
            "v1 preview must not be published in the canonical v2 contract"
        );
        assert!(
            doc["paths"]["/api/v2/series-mapping-commits"]["post"].is_object(),
            "durable v2 commit must stay registered"
        );
    }

    /// #5715: the canonical projection preview is an AIP-136 custom method on
    /// the lowerCamelCase `continuityPlans` resource, and the thread collection
    /// read is an AIP-122 nested collection. Both publish the frozen wire DTOs;
    /// neither v1 alias leaks into the v2 contract, while the durable v2 commit
    /// stays registered for the confirmation step.
    #[test]
    fn reading_order_v2_operations_are_in_v2_contract() {
        let doc = document();
        let thread_orders = &doc["paths"]["/api/v2/threads/{thread_id}/readingOrders"]["get"];
        assert_eq!(thread_orders["operationId"], "list_thread_reading_orders");
        assert_eq!(
            thread_orders["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ThreadReadingOrdersResponse"
        );
        for schema in [
            "ThreadReadingOrdersResponse",
            "ReadingOrderResponse",
            "ReadingOrderItemResponse",
        ] {
            assert!(
                doc["components"]["schemas"][schema].is_object(),
                "missing {schema} in v2 contract"
            );
        }
        assert!(
            doc["paths"]["/api/v1/continuity-plans/{plan_id}/reading-orders/project-preview"]
                .is_null(),
            "v1 preview must not be published in the canonical v2 contract"
        );
        assert!(
            doc["paths"]["/api/v2/continuityPlans/{plan_id}:previewReadingOrderProjection"]
                .is_null(),
            "the retired Plan projection preview must not be published"
        );
        assert!(
            doc["paths"]["/api/v2/continuity-plans/{plan_id}/reading-orders/project"].is_null(),
            "the retired Plan projection commit must not be published"
        );
    }

    /// The issue read-state and reader-context operations moved from their
    /// `/api/v1/issues/{id}:action` URLs to v2 resources. Every method must stay
    /// in both the domain document and the aggregate runtime contract with its
    /// stable operationId and a success response.
    #[test]
    fn issue_read_state_operations_are_in_runtime_contract() {
        let domain = serde_json::to_value(crate::issue_read_state::issue_read_state_openapi())
            .expect("issue read-state OpenAPI");
        let aggregate = document();
        for (path, method, operation_id, success) in [
            (
                "/api/v2/issues/{issue_id}/read-markers",
                "post",
                "issue_read_state_mark_read",
                "204",
            ),
            (
                "/api/v2/issues/{issue_id}/read-markers",
                "delete",
                "issue_read_state_mark_unread",
                "204",
            ),
            (
                "/api/v2/issues/{issue_id}/position",
                "put",
                "issue_read_state_move",
                "204",
            ),
            (
                "/api/v2/issue-read-markers",
                "post",
                "issue_read_state_bulk_mark_read",
                "200",
            ),
            (
                "/api/v2/issue-read-marker-removals",
                "post",
                "issue_read_state_bulk_mark_unread",
                "200",
            ),
            (
                "/api/v2/issue-read-operations/{operation_id}",
                "get",
                "issue_read_operation_get",
                "200",
            ),
            (
                "/api/v2/issue-read-operations/{operation_id}/undo",
                "post",
                "issue_read_operation_undo",
                "200",
            ),
            (
                "/api/v2/issues/{issue_id}/reader-context",
                "get",
                "issue_read_state_reader_context",
                "200",
            ),
        ] {
            for (name, doc) in [("domain", &domain), ("aggregate", &aggregate)] {
                let operation = &doc["paths"][path][method];
                assert!(
                    operation.is_object(),
                    "missing {method} {path} in {name} contract"
                );
                assert_eq!(operation["operationId"], operation_id, "{name}");
                assert!(
                    operation["responses"][success].is_object(),
                    "{method} {path} has no {success} response in {name} contract"
                );
            }
        }
    }

    /// #6205 retired the standalone Identity Inbox. Its operations must be
    /// absent from the generated contract, not merely hidden in the UI.
    #[test]
    fn retired_identity_inbox_operations_are_absent() {
        let document = document();
        let retired: Vec<&str> = document["paths"]
            .as_object()
            .expect("paths")
            .keys()
            .map(String::as_str)
            .filter(|path| path.contains("identity-inbox"))
            .collect();
        assert!(
            retired.is_empty(),
            "retired identity-inbox operations remain in the contract: {retired:?}"
        );
    }

    fn operation_set(document: &Value) -> Vec<(String, String)> {
        let mut operations = vec![];
        if let Some(paths) = document["paths"].as_object() {
            for (path, item) in paths {
                for method in item.as_object().expect("path item").keys() {
                    operations.push((method.clone(), path.clone()));
                }
            }
        }
        operations.sort();
        operations
    }

    #[test]
    fn every_operation_is_generated_and_documented() {
        let document = document();
        // Discover operations from the generated contract itself. The separate
        // Python parity guard independently compares this contract to the real
        // Axum service, native ingress and deployed Vercel rewrites.
        let operations = operation_set(&document);
        assert!(!operations.is_empty(), "native OpenAPI must not be empty");
        for (method, path) in operations {
            let operation = &document["paths"][path.as_str()][method.as_str()];
            assert!(
                operation["operationId"].as_str().is_some(),
                "missing generated operationId for {method} {path}"
            );
            let responses = operation["responses"]
                .as_object()
                .expect("documented operation responses");
            if !responses.keys().any(|code| code.starts_with('2')) {
                // Browser navigation operations (the GitHub OAuth start and
                // callback) answer with a redirect instead of a JSON success
                // body. Only a safe GET may publish that shape, and a
                // redirect-only operation must document 303 See Other.
                assert_eq!(method, "get", "missing 2xx response for {method} {path}");
                assert!(
                    responses.contains_key("303"),
                    "redirect-only operation must document 303 See Other: {method} {path}"
                );
            }
        }
        assert!(document["components"]["securitySchemes"]["HTTPBearer"].is_object());
    }

    /// Reading Plan HTTP operations are retired; canonical Reading List and
    /// release-subscription operations remain.
    #[test]
    fn retired_reading_plan_operations_are_not_documented() {
        let document = document();
        for path in [
            "/api/v2/continuity-plans/",
            "/api/v2/continuity-plans/from-reading-order",
            "/api/v2/continuity-plans/{plan_id}",
            "/api/v2/continuity-plans/{plan_id}/membership",
            "/api/v2/continuity-plans/{plan_id}/reader",
            "/api/v2/continuity-plans/{plan_id}/recovery",
            "/api/v2/continuity-plans/{plan_id}/release-sources/",
            "/api/v2/continuity-plans/release-sources/",
        ] {
            assert!(
                document["paths"].get(path).is_none(),
                "retired Reading Plan path still published: {path}"
            );
        }
        for schema in [
            "ContinuityPlanLane",
            "ContinuityPlanNode",
            "ContinuityPlanWrite",
            "ContinuityPlanResponse",
            "ContinuityPlanListItem",
            "ReadingOrderProjectionRequest",
            "ReadingOrderProjectionEntry",
            "ReadingOrderProjectionConflict",
            "ReadingOrderProjectionPreview",
            "ReadingOrderProjectionResult",
            "ReadingOrderAdoptRequest",
            "ReleaseSourceCreate",
            "ReleaseSourceUpdate",
            "ReadingPlanReleaseSourceStatus",
            "ReadingPlanMemberIssue",
            "ReadingPlanSourceSnapshot",
            "ReadingPlanSourcePlacementView",
            "ReadingPlanProgress",
            "ReadingPlanMembershipResponse",
            "ReadingPlanDependencyLink",
            "ReadingPlanDependencyLinkRequest",
        ] {
            assert!(
                document["components"]["schemas"].get(schema).is_none(),
                "retired Reading Plan schema still published: {schema}"
            );
        }
        for path in [
            "/api/v2/releases/sources",
            "/api/v2/releases/sources/candidates",
            "/api/v2/releases/sources/{source_id}",
            "/api/v2/releases/sync/status",
            "/api/v2/releases/sync/runs",
        ] {
            assert!(
                document["paths"].get(path).is_some(),
                "canonical release-subscription path missing: {path}"
            );
        }
    }

    /// The v2 collection CRUD (#5710) must be published with stable operation
    /// ids and no `/detail` action path.
    #[test]
    fn reading_order_groups_v2_operations_are_in_runtime_contract() {
        let document = document();
        for (path, method, operation_id, success) in [
            (
                "/api/v2/readingOrderGroups",
                "get",
                "reading_order_groups_list",
                "200",
            ),
            (
                "/api/v2/readingOrderGroups",
                "post",
                "reading_order_groups_create",
                "201",
            ),
            (
                "/api/v2/readingOrderGroups/{group_id}",
                "get",
                "reading_order_groups_get",
                "200",
            ),
            (
                "/api/v2/readingOrderGroups/{group_id}",
                "patch",
                "reading_order_groups_update",
                "200",
            ),
            (
                "/api/v2/readingOrderGroups/{group_id}",
                "delete",
                "reading_order_groups_delete",
                "204",
            ),
        ] {
            let operation = &document["paths"][path][method];
            assert!(
                operation.is_object(),
                "missing {method} {path} in v2 contract"
            );
            assert_eq!(operation["operationId"], operation_id, "{method} {path}");
            assert!(
                operation["responses"][success].is_object(),
                "{method} {path} missing {success}"
            );
        }
        assert!(
            document["paths"]
                .get("/api/v2/readingOrderGroups/{group_id}/detail")
                .is_none(),
            "v2 must not publish a /detail action path"
        );
        assert_fields(
            &document,
            "DependencyGroupDetailResponse",
            &["id", "name", "created_at", "memberships", "linked_lists"],
        );
    }

    fn schema_properties(document: &Value, name: &str) -> Value {
        document["components"]["schemas"][name]["properties"].clone()
    }

    fn assert_fields(document: &Value, name: &str, fields: &[&str]) {
        let properties = schema_properties(document, name);
        for field in fields {
            assert!(
                properties.get(*field).is_some(),
                "known UI field {name}.{field} disappeared from the live contract"
            );
        }
    }

    #[test]
    fn retired_bootstrap_and_session_initialization_stay_unpublished() {
        // #4299: the whole-library Roll bootstrap and the session-initializing
        // POST were deleted. Re-publishing either one fails here.
        let document = document();
        assert!(
            document["paths"].get("/api/v2/roll/bootstrap").is_none(),
            "GET /api/v2/roll/bootstrap was retired by #4299"
        );
        assert!(
            document["paths"]["/api/v2/readingSessions"]
                .get("post")
                .is_none(),
            "POST /api/v2/readingSessions was retired by #4299"
        );
        let schemas = document["components"]["schemas"]
            .as_object()
            .expect("schemas object");
        for name in schemas.keys() {
            assert!(
                !name.starts_with("Bootstrap")
                    && name != "ReadingSessionCreatedResponse"
                    && name != "InitializeSessionRequest",
                "retired bootstrap schema {name} is still published"
            );
        }
    }

    #[test]
    fn scoped_roll_responses_keep_their_typed_ui_fields() {
        let document = document();
        assert_fields(
            &document,
            "RollDieStateResponse",
            &["die", "ladder", "default_die", "last_roll"],
        );
        assert_fields(
            &document,
            "RollEligibleIssueIdsResponse",
            &[
                "die",
                "issue_ids",
                "thread_ids",
                "pool_reason",
                "graph_status",
            ],
        );
    }

    #[test]
    fn thread_request_contract_types_mask_union_and_credit_objects() {
        let doc = document();

        // ThreadCreateRequest.manual_creator_credits should be an array with
        // items.$ref pointing to ManualCreatorCreditRequest
        let create = &doc["paths"]["/api/v2/threads"]["post"];
        let create_body = &create["requestBody"]["content"]["application/json"]["schema"];
        let create_ref = create_body["$ref"].as_str().unwrap();
        let create_schema = &doc["components"]["schemas"]
            [create_ref.strip_prefix("#/components/schemas/").unwrap()];
        let credits_prop = &create_schema["properties"]["manual_creator_credits"];
        assert_eq!(
            credits_prop["type"], "array",
            "create manual_creator_credits type"
        );
        assert_eq!(
            credits_prop["items"]["$ref"].as_str().unwrap(),
            "#/components/schemas/ManualCreatorCreditRequest",
            "create manual_creator_credits items ref"
        );

        // ManualCreatorCreditRequest component should exist with optional name/roles
        let req_credit = &doc["components"]["schemas"]["ManualCreatorCreditRequest"];
        assert!(req_credit.is_object(), "ManualCreatorCreditRequest exists");
        assert!(
            req_credit["properties"]["name"].is_object(),
            "name is property"
        );
        assert!(
            req_credit["properties"]["roles"].is_object(),
            "roles is property"
        );
        let required = req_credit.get("required");
        if let Some(arr) = required.and_then(|r| r.as_array()) {
            assert!(
                !arr.iter()
                    .any(|r| r.as_str() == Some("name") || r.as_str() == Some("roles")),
                "name and roles are not required"
            );
        }

        // ThreadPatchRequest.manual_creator_credits should be nullable array
        // with items.$ref to ManualCreatorCreditRequest
        let patch = &doc["paths"]["/api/v2/threads/{thread_id}"]["patch"];
        let patch_body = &patch["requestBody"]["content"]["application/json"]["schema"];
        let patch_ref = patch_body["$ref"].as_str().unwrap();
        let patch_schema =
            &doc["components"]["schemas"][patch_ref.strip_prefix("#/components/schemas/").unwrap()];
        let patch_credits_prop = &patch_schema["properties"]["manual_creator_credits"];
        assert!(
            patch_credits_prop["type"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t.as_str() == Some("array")),
            "patch manual_creator_credits allows array"
        );
        assert_eq!(
            patch_credits_prop["items"]["$ref"].as_str().unwrap(),
            "#/components/schemas/ManualCreatorCreditRequest",
            "patch manual_creator_credits items ref"
        );

        // ThreadPatchRequest.update_mask should have oneOf (string or array of strings)
        // with no null branch
        let mask_prop = &patch_schema["properties"]["update_mask"];
        assert!(mask_prop.get("oneOf").is_some(), "update_mask has oneOf");
        let one_of = mask_prop["oneOf"].as_array().unwrap();
        assert_eq!(one_of.len(), 2, "update_mask oneOf has 2 options");
        // The oneOf should contain exactly a string type and an array of strings
        let has_string = one_of
            .iter()
            .any(|item| item.get("type").and_then(|t| t.as_str()) == Some("string"));
        let has_string_array = one_of.iter().any(|item| {
            item.get("type").and_then(|t| t.as_str()) == Some("array")
                && item.get("items").is_some()
        });
        assert!(has_string, "update_mask oneOf contains string type");
        assert!(
            has_string_array,
            "update_mask oneOf contains array of strings"
        );
        // Check that update_mask is not in required (it's optional)
        if let Some(required) = patch_schema.get("required").and_then(|r| r.as_array()) {
            assert!(
                !required.iter().any(|r| r.as_str() == Some("update_mask")),
                "update_mask is not required"
            );
        }

        // ThreadPatchPrecondition.manual_creator_credits.items.$ref should point to request DTO
        let precond = &doc["components"]["schemas"]["ThreadPatchPrecondition"];
        assert_eq!(
            precond["properties"]["manual_creator_credits"]["items"]["$ref"]
                .as_str()
                .unwrap(),
            "#/components/schemas/ManualCreatorCreditRequest",
            "precondition manual_creator_credits items ref"
        );

        // ThreadResponse.manual_creator_credits.items.$ref should remain ManualCreatorCredit (response DTO)
        let response = &doc["components"]["schemas"]["ThreadResponse"];
        assert_eq!(
            response["properties"]["manual_creator_credits"]["items"]["$ref"]
                .as_str()
                .unwrap(),
            "#/components/schemas/ManualCreatorCredit",
            "response manual_creator_credits items ref stays response DTO"
        );
    }
}
