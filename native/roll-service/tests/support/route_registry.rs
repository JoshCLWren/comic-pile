//! Source-level enumeration of the single application route registry (#6754).
//!
//! Most families register routes with literal `.route("path", method(...))`
//! calls, but a few merge `utoipa_axum` contract routers whose method/path
//! pairs live in `#[utoipa::path(...)]` attributes. The equivalence proof
//! reads both shapes from the real Rust sources, never from docs fragments.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Normalized `(METHOD, /path)` pairs.
pub type RouteSet = BTreeSet<(String, String)>;

/// The service source root (`native/roll-service/src`).
fn source_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// Parse `.route("path", method(handler)...)` registrations, including
/// chained method routers (`get(h).post(h)`), from Rust source text.
pub fn parse_registered_routes(source: &str) -> RouteSet {
    let mut result = RouteSet::new();
    for route in source.split(".route(").skip(1) {
        let Some(rest) = route.trim_start().strip_prefix('"') else {
            continue;
        };
        let (path, tail) = rest.split_once('"').expect("literal route path");
        let mut depth = 1;
        let mut methods = 0;
        for (offset, character) in tail.char_indices() {
            match character {
                '(' => {
                    if depth == 1 {
                        let method = tail[..offset]
                            .trim_end()
                            .rsplit(|c: char| !c.is_ascii_alphabetic())
                            .next()
                            .unwrap();
                        assert!(
                            matches!(
                                method,
                                "get"
                                    | "post"
                                    | "patch"
                                    | "put"
                                    | "delete"
                                    | "options"
                                    | "head"
                                    | "trace"
                                    | "connect"
                            ),
                            "unsupported route method expression for {path}: {method}"
                        );
                        result.insert((method.to_uppercase(), path.to_owned()));
                        methods += 1;
                    }
                    depth += 1;
                }
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
        assert!(methods > 0, "no method found for {path}");
    }
    result
}

/// Every route the inner application router mounts: literal family routes
/// plus the utoipa contract routers merged from `mount` (#6762, #6765, #6684).
/// Returns the registrations and the retired-alias tombstones separately.
pub fn inner_route_registrations() -> (RouteSet, RouteSet) {
    let routes_dir = source_root().join("routes");
    let mut inner = RouteSet::new();
    let mut tombstones = RouteSet::new();
    for entry in std::fs::read_dir(routes_dir).expect("routes directory") {
        let path = entry.expect("routes entry").path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name == "mod.rs" || !name.ends_with(".rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("family routes file");
        let routes = parse_registered_routes(&text);
        if name == "retired_aliases.rs" {
            tombstones = routes.clone();
        }
        inner.extend(routes);
        inner.extend(contract_routes(&text));
    }
    (inner, tombstones)
}

/// Follow `.merge(<module>::contract_routes()` in one family file and resolve
/// the `utoipa_axum::routes!(handler...)` lists in that module.
pub fn contract_routes(family_source: &str) -> RouteSet {
    // Comments mention contract routers too; only code mounts them.
    let code: String = family_source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut result = RouteSet::new();
    for (position, _) in code.match_indices("contract_routes()") {
        let before = &code[..position];
        // An unqualified test call must not borrow a path separator from
        // an unrelated import or expression earlier in the file.
        let Some(qualifier) = before.trim_end().strip_suffix("::") else {
            continue;
        };
        let module_path = qualifier
            .trim_end()
            .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':'))
            .next()
            .unwrap()
            .trim_start_matches(':');
        let file = module_file(module_path);
        let source =
            std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        for handler in contract_route_handlers(&source) {
            let (handler_module, fn_name) = match handler.rsplit_once("::") {
                Some((handler_path, name)) => {
                    (handler_module_path(module_path, handler_path), name)
                }
                None => (module_path.to_owned(), handler.as_str()),
            };
            let handler_file = module_file(&handler_module);
            let handler_source = std::fs::read_to_string(&handler_file)
                .unwrap_or_else(|e| panic!("{}: {e}", handler_file.display()));
            let documented = utoipa_routes(&handler_source);
            let route = documented
                .get(fn_name)
                .unwrap_or_else(|| panic!("no #[utoipa::path] for routes! handler {handler}"));
            result.insert(route.clone());
        }
    }
    result
}

#[test]
fn contract_route_scan_recognizes_only_qualified_calls() {
    let source = r#"
        router.merge(reading_plan_sync::contract_routes().split_for_parts().0);
        use serde_json::json;
        let doc = serde_json::to_value(contract_routes().into_openapi());
    "#;
    assert_eq!(
        contract_routes(source),
        RouteSet::from([("GET".to_owned(), "/api/v2/cron/release-sync".to_owned())])
    );
}

/// Resolve the module part of a `routes!(...)` handler against the module
/// that owns `contract_routes()`.
///
/// `crate::` paths are absolute from the crate root. `self::` and
/// `super::` paths are relative to the owning module (each `super::`
/// drops one of its trailing segments). Any other path is relative to
/// the owning module first — `issue_import::import_issue` inside
/// `comicvine_v2` names `comicvine_v2::issue_import` — and is then tried
/// from the crate root, falling back to the owning-module form so a
/// missing file is reported at the child-module location.
fn handler_module_path(parent: &str, module_path: &str) -> String {
    let module_path = module_path.trim_start_matches(':');
    if let Some(rest) = module_path.strip_prefix("crate::") {
        return rest.to_owned();
    }
    if let Some(rest) = module_path.strip_prefix("self::") {
        return format!("{parent}::{rest}");
    }
    if module_path.starts_with("super::") {
        let mut parent_segments: Vec<&str> = parent
            .trim_start_matches(':')
            .split("::")
            .filter(|segment| !segment.is_empty() && *segment != "crate")
            .collect();
        let mut rest = module_path;
        while let Some(stripped) = rest.strip_prefix("super::") {
            parent_segments.pop();
            rest = stripped;
        }
        parent_segments.push(rest);
        return parent_segments.join("::");
    }
    let nested = format!("{parent}::{module_path}");
    if module_file(&nested).is_file() {
        nested
    } else if module_file(module_path).is_file() {
        module_path.to_owned()
    } else {
        nested
    }
}

/// Resolve a module path to its source file.
///
/// Segments map to directories under `src`, trying the flat file form
/// before the directory form at the leaf: `a::b` resolves to
/// `src/a/b.rs` or `src/a/b/mod.rs`, whichever exists. A leading
/// `crate` segment names the crate root and is dropped. When neither
/// form exists the `.rs` form is returned so callers' error messages
/// name the expected location.
fn module_file(module_path: &str) -> PathBuf {
    let mut segments: Vec<&str> = module_path
        .trim_start_matches(':')
        .split("::")
        .filter(|segment| !segment.is_empty())
        .collect();
    if segments.first() == Some(&"crate") {
        segments.remove(0);
    }
    let mut path = source_root();
    for segment in segments {
        path.push(segment);
    }
    let flat = path.with_extension("rs");
    if flat.is_file() {
        return flat;
    }
    let nested = path.join("mod.rs");
    if nested.is_file() {
        nested
    } else {
        flat
    }
}

/// Handler paths named by `utoipa_axum::routes!(...)` calls inside the
/// `contract_routes()` function of one module.
fn contract_route_handlers(source: &str) -> Vec<String> {
    let Some(start) = source.find("fn contract_routes") else {
        return Vec::new();
    };
    let body = &source[start..];
    let open = body.find('{').expect("contract_routes body");
    let body = balanced(&body[open..], '{', '}');
    let mut handlers = Vec::new();
    let mut rest = body;
    while let Some(position) = rest.find("routes!(") {
        let after = &rest[position + "routes!(".len()..];
        let arguments = balanced_tail(after, '(', ')');
        handlers.extend(
            arguments
                .split(',')
                .map(str::trim)
                .filter(|handler| !handler.is_empty())
                .map(str::to_owned),
        );
        rest = &after[arguments.len()..];
    }
    handlers
}

/// Map each handler name in one module to its documented `(METHOD, path)`.
fn utoipa_routes(source: &str) -> BTreeMap<String, (String, String)> {
    let mut result = BTreeMap::new();
    let mut rest = source;
    const ATTRIBUTE: &str = "#[utoipa::path(";
    while let Some(position) = rest.find(ATTRIBUTE) {
        let attribute = &rest[position..];
        let content = balanced_tail(&attribute[ATTRIBUTE.len()..], '(', ')');
        let consumed = ATTRIBUTE.len() + content.len() + 1;
        let tail = &attribute[consumed..];
        let fn_position = tail.find("fn ").expect("utoipa path followed by handler") + 3;
        let name: String = tail[fn_position..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let method = content
            .trim_start()
            .split(|c: char| !c.is_ascii_alphabetic())
            .next()
            .expect("utoipa method");
        assert!(
            matches!(
                method,
                "get"
                    | "post"
                    | "patch"
                    | "put"
                    | "delete"
                    | "options"
                    | "head"
                    | "trace"
                    | "connect"
            ),
            "unsupported utoipa method expression: {method}"
        );
        let path_key = "path = \"";
        let path_start = content.find(path_key).expect("utoipa path") + path_key.len();
        let path_end = content[path_start..].find('"').expect("utoipa path end") + path_start;
        result.insert(
            name,
            (
                method.to_ascii_uppercase(),
                content[path_start..path_end].to_owned(),
            ),
        );
        rest = &rest[position + consumed..];
    }
    result
}

/// Method/path pairs retired at the ingress itself, parsed from the single
/// `RETIRED_AT_INGRESS` list in `src/ingress.rs` (#4299, #4340, #3230).
/// Entries are balanced `(method, path)` tuples parsed whitespace-tolerantly:
/// rustfmt may wrap a long tuple across lines, and a single-line anchor
/// silently skipped such an entry (#3230 review), leaving its disjointness
/// unenforced. Full-line comments are dropped first, as in `contract_routes`.
pub fn retired_at_ingress_routes() -> RouteSet {
    let ingress =
        std::fs::read_to_string(source_root().join("ingress.rs")).expect("ingress source");
    let declaration = ingress
        .find("const RETIRED_AT_INGRESS")
        .expect("retired-at-ingress list");
    let list_start = ingress[declaration..]
        .find("= &[")
        .expect("retired-at-ingress list opening")
        + declaration
        + "= &[".len();
    let region = &ingress[list_start..];
    let end = region.find("];").expect("retired-at-ingress list end");
    let code: String = region[..end]
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut result = RouteSet::new();
    let mut rest = code.as_str();
    while let Some(open) = rest.find('(') {
        let content = balanced_tail(&rest[open + 1..], '(', ')');
        let mut literals: Vec<&str> = Vec::new();
        let mut tail = content;
        while let Some(start) = tail.find('"') {
            let after_start = &tail[start + 1..];
            let close = after_start.find('"').expect("retired literal end");
            assert!(
                !after_start[..close].contains('\\'),
                "retired literals carry no escapes: {}",
                &after_start[..close]
            );
            literals.push(&after_start[..close]);
            tail = &after_start[close + 1..];
        }
        assert_eq!(
            literals.len(),
            2,
            "each retired entry is one (method, path) tuple, got {content:?}"
        );
        let (method, path) = (literals[0], literals[1]);
        assert!(
            !method.is_empty()
                && method
                    .chars()
                    .all(|c| c.is_ascii_alphabetic() && c.is_ascii_uppercase()),
            "retired method must be an uppercase HTTP verb: {method:?}"
        );
        assert!(
            path.starts_with('/'),
            "retired path must be absolute: {path:?}"
        );
        result.insert((method.to_owned(), path.to_owned()));
        rest = &rest[open + 1 + content.len() + 1..];
    }
    result
}

/// Content between a balanced `open`/`close` pair in `source`.
fn balanced(source: &str, open: char, close: char) -> &str {
    balanced_from(source, open, close, 0)
}

/// Content after an already-consumed `open`, up to its matching `close`.
fn balanced_tail(source: &str, open: char, close: char) -> &str {
    balanced_from(source, open, close, 1)
}

fn balanced_from(source: &str, open: char, close: char, mut depth: usize) -> &str {
    for (offset, character) in source.char_indices() {
        if character == open {
            depth += 1;
        } else if character == close {
            depth = depth.checked_sub(1).expect("unbalanced delimiters");
            if depth == 0 {
                return &source[..offset];
            }
        }
    }
    panic!("unbalanced {open}{close} delimiters")
}
