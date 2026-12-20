//! Generated contracts for native operations retaining their original method/path.
//! These supplement the canonical v2 contract without retaining Python handlers.
//!
//! Same-path families self-register their retained contracts via
//! `routes::same_path_openapi_all()` (derived from `src/routes/` by `build.rs`),
//! exactly like the v2 side self-registers via `routes::openapi_all()`. Adding or
//! changing a same-path family touches only that family's file — there is no
//! central merge list to edit (#7425).
use utoipa::OpenApi;

#[derive(utoipa::OpenApi)]
// Both v1 same-path documentation families intentionally dropped from this list:
// #5532 moved issue read-state reads to canonical v2 (identity-inbox retired in
// #6205), and #5528 moved continuity-plans/reading-plan-sync/undo to v2. The
// taste discovery read/dismiss contract retired with the dead Roll taste
// surface in #6284. Keep these removals; those operations have no live surface.
#[openapi(paths(
    crate::creators::list_creators_documentation,
    crate::creators::get_summaries_documentation,
))]
struct SamePathApi;

/// Preserve shared DTOs while giving each mounted alias its own operation ID.
fn alias_item(
    mut item: utoipa::openapi::path::PathItem,
    alias: &str,
) -> utoipa::openapi::path::PathItem {
    let suffix: String = alias
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect();
    for operation in [
        &mut item.get,
        &mut item.put,
        &mut item.post,
        &mut item.delete,
        &mut item.options,
        &mut item.head,
        &mut item.patch,
        &mut item.trace,
    ]
    .into_iter()
    .flatten()
    {
        if let Some(id) = operation.operation_id.as_mut() {
            id.push_str("__");
            id.push_str(&suffix);
        }
    }
    item
}

/// Generate the same-path native contract from the handler DTO documentation.
pub fn same_path_openapi() -> utoipa::openapi::OpenApi {
    let mut document = crate::openapi::canonical_openapi()
        .merge_from(SamePathApi::openapi())
        // Same-path families self-register their retained contracts through the
        // build-derived `routes::same_path_openapi_all()`. The canonical v2
        // contract is merged first, so its schemas win on any overlap and each
        // same-path family contributes only what the v2 document does not already
        // publish (for example the retained v1 CBL reads and thread actions).
        .merge_from(crate::routes::same_path_openapi_all());

    // #4549: /api/v1/auth/* and /api/auth/* are retired at the router, the
    // Vercel ingress and here. Only /api/v2/auth/* is published to clients; do
    // not reintroduce alias paths into this generated contract.
    let alias = "/api/v1/issues/{issue_id}/dependencies";
    if let Some(item) = document
        .paths
        .paths
        .get("/api/v2/issues/{issue_id}/dependencies")
        .cloned()
    {
        document
            .paths
            .paths
            .insert(alias.to_string(), alias_item(item, alias));
    }

    document
}
#[cfg(test)]
mod tests {
    use super::*;

    /// #7425: same-path registration stays per-family and self-registered,
    /// like the v2 side. The central same-path file must delegate to
    /// `routes::same_path_openapi_all()` and must not hand-list per-family
    /// merges. Each same-path route family owns its `same_path_openapi`
    /// registration, and the derived aggregate publishes every same-path-only
    /// operation.
    #[test]
    fn same_path_registration_is_not_centralized() {
        let same_path_rs = include_str!("same_path_openapi.rs");
        assert!(
            same_path_rs.contains("routes::same_path_openapi_all()"),
            "central same-path file must delegate to routes::same_path_openapi_all()"
        );
        // No hand-maintained per-family merge list remains in the central file:
        // each family's contribution now comes only from the derived aggregate.
        // Derive the declaring families from src/routes so a newly added or
        // removed same_path_openapi family is picked up without editing this
        // test (the hand-maintained list was the #7425 review gap).
        let src_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let routes_dir = src_root.join("routes");
        let mut families: Vec<String> = std::fs::read_dir(&routes_dir)
            .unwrap_or_else(|error| panic!("read {routes_dir:?}: {error}"))
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let name = entry.file_name().to_string_lossy().to_string();
                let family = name.strip_suffix(".rs")?.to_string();
                let source = std::fs::read_to_string(entry.path()).ok()?;
                source
                    .lines()
                    .any(|line| line.trim().starts_with("pub(crate) fn same_path_openapi"))
                    .then_some(family)
            })
            .collect();
        families.sort();
        assert!(
            !families.is_empty(),
            "expected at least one route family to declare same_path_openapi"
        );
        for family in &families {
            assert!(
                !same_path_rs.contains(&format!(".merge_from(crate::{family}::")),
                "central same-path file must not hand-list merge {family}"
            );
        }

        // Every discovered same-path route family self-registers via `same_path_openapi`.
        for family in &families {
            let path = routes_dir.join(format!("{family}.rs"));
            let source = std::fs::read_to_string(&path)
                .unwrap_or_else(|_| panic!("read {path:?}"));
            assert!(
                source
                    .lines()
                    .any(|line| line.trim().starts_with("pub(crate) fn same_path_openapi")),
                "{family} must declare pub(crate) fn same_path_openapi"
            );
        }

        // Independence proof: the derived aggregate publishes the same-path-only
        // operations, so a family that drops its registration disappears here.
        let doc = serde_json::to_value(same_path_openapi()).expect("same-path OpenAPI document");
        let paths = doc["paths"].as_object().expect("paths");
        assert!(
            paths.contains_key("/api/v1/issue-identity/cbl-sources/folders"),
            "cbl_catalog same-path family registered"
        );
        assert!(
            paths.contains_key("/api/v1/threads/{thread_id}:migrateToIssues"),
            "thread_issues same-path family registered"
        );
        assert!(
            paths.contains_key("/api/v1/threads/{thread_id}/dependency-order-check"),
            "thread_ordering same-path family registered"
        );
    }

    /// #4549: retired auth aliases must not be published in any generated
    /// contract, while every canonical v2 auth operation stays documented.
    #[test]
    fn auth_aliases_are_absent_from_the_published_contract() {
        let document = serde_json::to_value(same_path_openapi()).expect("OpenAPI");
        let paths = document["paths"].as_object().expect("paths");
        for operation in [
            "register",
            "login",
            "refresh",
            "logout",
            "csrf",
            "me",
            "forgot-password",
            "reset-password",
        ] {
            assert!(
                paths.contains_key(&format!("/api/v2/auth/{operation}")),
                "canonical /api/v2/auth/{operation} must stay published"
            );
            for prefix in ["/api/v1/auth", "/api/auth"] {
                let alias = format!("{prefix}/{operation}");
                assert!(
                    !paths.contains_key(&alias),
                    "retired alias {alias} must not be published"
                );
            }
        }
    }

    /// #5979: retired thread blocking/connected/dependency v1 aliases stay out
    /// of the same-path contract; their shared schemas survive through v2.
    #[test]
    fn same_path_contract_retires_thread_dependency_aliases() {
        let document = serde_json::to_value(same_path_openapi()).expect("OpenAPI");
        let schemas = document["components"]["schemas"]
            .as_object()
            .expect("schemas");
        assert!(
            schemas["ConnectedThreadInfo"].is_object(),
            "missing ConnectedThreadInfo"
        );
        let paths = document["paths"].as_object().expect("paths");
        for path in [
            "/api/v1/threads/{thread_id}:getBlockingInfo",
            "/api/v1/threads:getBlockingInfo",
            "/api/v1/threads/{thread_id}/connected",
            "/api/v1/threads/{thread_id}/dependencies",
            "/api/v1/threads/{thread_id}/issue-dependencies",
        ] {
            assert!(
                !paths.contains_key(path),
                "retired v1 operation {path} must not be published"
            );
        }
        for (path, method) in [
            ("/api/v1/threads/{thread_id}/dependency-order-check", "get"),
            ("/api/v2/threads/{thread_id}/eligibility", "get"),
            ("/api/v2/threads:explainEligibility", "post"),
            ("/api/v2/threads/{thread_id}/connections", "get"),
            ("/api/v2/threads/{thread_id}/dependencies", "get"),
            ("/api/v2/threads/{thread_id}/issueDependencies", "get"),
        ] {
            assert!(
                paths[path][method]["responses"]["200"].is_object(),
                "missing native 200 response for {method} {path}"
            );
        }
    }

    /// Every issue-identity / CBL-adoption operation routed to native Rust
    /// must keep its wire contract in the same-path document so the generated
    /// TypeScript client does not lose those methods when the Python handlers
    /// retire (#4843).
    #[test]
    fn same_path_contract_documents_all_issue_identity_operations() {
        let document = serde_json::to_value(same_path_openapi()).expect("OpenAPI");
        let paths = document["paths"].as_object().expect("paths");
        for (path, method) in [
            ("/api/v1/issue-identity/cbl-sources", "get"),
            ("/api/v1/issue-identity/cbl-sources/{list_id}", "get"),
            (
                "/api/v1/issue-identity/cbl-sources/by-comicvine-issue/{comicvine_issue_id}",
                "get",
            ),
        ] {
            let operation = &paths[path][method];
            assert!(
                operation.is_object(),
                "missing {method} {path} in same-path contract"
            );
            assert!(
                operation["responses"]["200"].is_object()
                    || operation["responses"]["201"].is_object(),
                "{method} {path} has no success response"
            );
        }
    }

    /// #6502: the v1 CBL comparison POST and reading-list candidate read are
    /// retired. Their wire contracts must be gone from the same-path document
    /// so the generated TypeScript client cannot call a removed operation; the
    /// canonical v2 operations live in `cbl_sources_v2` / `cbl_candidates_v2`.
    #[test]
    fn same_path_contract_drops_retired_cbl_compare_and_candidates() {
        let document = serde_json::to_value(same_path_openapi()).expect("OpenAPI");
        let paths = document["paths"].as_object().expect("paths");
        for (path, method) in [
            ("/api/v1/issue-identity/cbl-sources/compare", "post"),
            (
                "/api/v1/issue-identity/reading-lists/{list_id}/cbl-candidates",
                "get",
            ),
        ] {
            assert!(
                paths.get(path).is_none(),
                "retired {method} {path} must not remain in the same-path contract"
            );
        }
    }

    /// #6506: the v1 CBL adoption-preview, adoption-plan and reading-graph
    /// preview operations are retired. Their wire contracts must be gone from
    /// the same-path document so the generated TypeScript client cannot call a
    /// removed operation; the canonical v2 operations live in `cbl_sources_v2`.
    #[test]
    fn same_path_contract_drops_retired_cbl_adoption_operations() {
        let document = serde_json::to_value(same_path_openapi()).expect("OpenAPI");
        let paths = document["paths"].as_object().expect("paths");
        for path in [
            "/api/v1/issue-identity/cbl/{list_id}/adoption-preview",
            "/api/v1/issue-identity/cbl/{list_id}/adoption-plan",
            "/api/v1/issue-identity/cbl/{list_id}/reading-graph-preview",
        ] {
            assert!(
                !paths.contains_key(path),
                "retired v1 operation {path} must not be published"
            );
        }
    }

    /// The three dispatcher-served same-path thread issue-management actions
    /// (#4832 part D: migrateToIssues, migrateToIssuesSimple, setCurrentIssue)
    /// must keep their wire contract in the same-path document so the
    /// generated TypeScript client keeps those methods when the retained
    /// Python declarations retire.
    #[test]
    fn same_path_contract_documents_all_thread_issue_operations() {
        let document = serde_json::to_value(same_path_openapi()).expect("OpenAPI");
        let paths = document["paths"].as_object().expect("paths");
        for (path, method, success) in [
            ("/api/v1/threads/{thread_id}:migrateToIssues", "post", "200"),
            (
                "/api/v1/threads/{thread_id}:migrateToIssuesSimple",
                "post",
                "200",
            ),
            ("/api/v1/threads/{thread_id}:setCurrentIssue", "post", "200"),
        ] {
            let operation = &paths[path][method];
            assert!(
                operation.is_object(),
                "missing {method} {path} in same-path contract"
            );
            assert!(
                operation["responses"][success].is_object(),
                "{method} {path} has no {success} response"
            );
        }
    }

    /// #6756: the retired v1 thread lifecycle and ordering operations must not
    /// be published. The inner router proves every one of them answers the
    /// native JSON 404 (`retired_unowned_legacy_routes_return_404_in_inner_router`
    /// plus the tombstones in `routes/retired_aliases.rs`), so documenting them
    /// would keep a wire authority no deployment serves. The still-mounted
    /// dependency order check and the #5707 migration actions keep their
    /// contract. The unversioned GET /api/threads/{thread_id} detail alias is
    /// a plain mounted route (the handler can carry only one OpenAPI path) and
    /// is intentionally not published here.
    #[test]
    fn same_path_contract_drops_retired_v1_thread_operations() {
        let document = serde_json::to_value(same_path_openapi()).expect("OpenAPI");
        let paths = document["paths"].as_object().expect("paths");
        for path in [
            "/api/v1/threads/",
            "/api/v1/threads/check-duplicates",
            "/api/v1/threads/excluded/threads",
            "/api/v1/threads/reactivate",
            "/api/v1/threads/stale",
            "/api/v1/threads/{thread_id}",
            "/api/v1/threads/{thread_id}/exclude",
            "/api/v1/threads/{thread_id}/restore",
            "/api/v1/threads/{thread_id}/test-backdate",
            "/api/v1/threads/{thread_id}/issues:validateOrder",
            "/api/v1/threads/{thread_id}/reading-orders",
        ] {
            assert!(
                !paths.contains_key(path),
                "retired v1 thread operation {path} must not be published"
            );
        }
        for (path, method) in [
            ("/api/v1/threads/{thread_id}/dependency-order-check", "get"),
            ("/api/v1/threads/{thread_id}:migrateToIssues", "post"),
            ("/api/v2/threads", "get"),
            ("/api/v2/threads/{thread_id}", "get"),
        ] {
            assert!(
                paths[path][method].is_object(),
                "live {method} {path} must stay published"
            );
        }
    }

    #[test]
    fn same_path_contract_claims_release_sync_status() {
        let document = same_path_openapi();
        let item = document
            .paths
            .paths
            .get("/api/v2/releases/sync/status")
            .expect("canonical release-sync status operation");
        let operation = item.get.as_ref().expect("GET status operation");
        assert_eq!(
            operation.operation_id.as_deref(),
            Some("release_sync_status")
        );
        assert!(
            !document
                .paths
                .paths
                .contains_key("/api/v2/reading-plan-sync/status"),
            "retired Plan sync status must not be published"
        );
    }

    /// The generated frontend client declares one property per operation id, so
    /// the canonical v2 preview operation must keep a unique operation id
    /// identical to the wire contract after the retired v1 `documentation`
    /// alias was dropped (#6760).
    #[test]
    fn preview_operations_keep_unique_python_operation_ids() {
        let document = same_path_openapi();
        let expected = [("/api/v2/seriesMappings:preview", "preview_series_mappings")];
        let mut seen = std::collections::HashSet::new();
        for (path, operation_id) in expected {
            let item = document
                .paths
                .paths
                .get(path)
                .unwrap_or_else(|| panic!("missing native preview path {path}"));
            let operation = item
                .get
                .as_ref()
                .or(item.post.as_ref())
                .unwrap_or_else(|| panic!("missing preview operation for {path}"));
            assert_eq!(operation.operation_id.as_deref(), Some(operation_id));
            assert!(
                seen.insert(operation_id),
                "duplicate preview operation id {operation_id}"
            );
        }
    }

    /// #3230: the session-keyed undo restore is deleted, so its path and
    /// its full-session response schema must stay unpublished. #5886 retired
    /// the read-only session and snapshot drill-downs beside it.
    #[test]
    fn same_path_contract_preserves_migrated_session_and_undo_wire_contract() {
        let document = serde_json::to_value(same_path_openapi()).expect("OpenAPI");
        let paths = document["paths"].as_object().expect("paths");
        for path in [
            "/api/v2/readingSessions",
            "/api/v2/readingSessions/{session_id}",
            "/api/v2/readingSessions/{session_id}/details",
            "/api/v2/readingSessions/{session_id}/snapshots",
            "/api/v2/undo/{session_id}/snapshots",
            "/api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore",
        ] {
            assert!(
                !paths.contains_key(path),
                "retired session operation {path} must not be published"
            );
        }

        let schemas = document["components"]["schemas"]
            .as_object()
            .expect("schemas");
        for retired in [
            "SessionDetailsResponse",
            "SessionSnapshotsResponse",
            "UndoSnapshotsResponse",
            "ListReadingSessionsResponse",
            "ReadingSessionResource",
            "UndoApplyResponse",
            "SessionActiveThread",
            "SessionThreadSummary",
            "SessionTag",
            "SessionBandwidthState",
            "SessionIntentState",
        ] {
            assert!(
                !schemas.contains_key(retired),
                "retired schema {retired} must not be published"
            );
        }
    }

    /// #6284 retired the dead Roll taste surface. Its v1 read/dismiss paths
    /// must stay out of the published same-path contract, not merely undocumented.
    #[test]
    fn same_path_contract_retires_taste_discovery_operations() {
        let document = serde_json::to_value(same_path_openapi()).expect("OpenAPI");
        let paths = document["paths"].as_object().expect("paths");
        for path in [
            "/api/v1/taste/discoveries",
            "/api/v1/taste/discoveries/{signal_id}/dismiss",
            "/api/v1/users/me/taste-signals",
            "/api/v1/users/me/taste-signals/{signal_type}/{external_key}/verdict",
        ] {
            assert!(
                !paths.contains_key(path),
                "retired taste operation {path} must not be published"
            );
        }
        let taste_schemas: Vec<&String> = document["components"]["schemas"]
            .as_object()
            .expect("schemas")
            .keys()
            .filter(|name| name.contains("Taste"))
            .collect();
        assert!(
            taste_schemas.is_empty(),
            "retired taste schemas must not be published: {taste_schemas:?}"
        );
    }
}
