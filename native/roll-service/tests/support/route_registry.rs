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
fn contract_routes(family_source: &str) -> RouteSet {
    // Comments mention contract routers too; only code mounts them.
    let code: String = family_source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut result = RouteSet::new();
    for (position, _) in code.match_indices("contract_routes()") {
        let before = &code[..position];
        let Some(module_end) = before.rfind("::") else {
            continue;
        };
        let module = before[..module_end]
            .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .next()
            .unwrap();
        let file = module_file(module);
        let source =
            std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        for handler in contract_route_handlers(&source) {
            let (handler_module, fn_name) = match handler.rsplit_once("::") {
                Some((module_path, name)) => (
                    module_path.rsplit("::").next().expect("handler module"),
                    name,
                ),
                None => (module, handler.as_str()),
            };
            let handler_file = module_file(handler_module);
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

/// Resolve a module name to its source file.
fn module_file(module: &str) -> PathBuf {
    let root = source_root();
    let flat = root.join(format!("{module}.rs"));
    if flat.is_file() {
        flat
    } else {
        root.join(module).join("mod.rs")
    }
}

/// Handler paths named by `utoipa_axum::routes!(...)` calls inside the
/// `contract_routes()` function of one module.
fn contract_route_handlers(source: &str) -> Vec<String> {
    let Some(start) = source.find("fn contract_routes()") else {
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
/// `RETIRED_AT_INGRESS` list in `src/ingress.rs` (#4299, #4340).
pub fn retired_at_ingress_routes() -> RouteSet {
    let ingress =
        std::fs::read_to_string(source_root().join("ingress.rs")).expect("ingress source");
    let declaration = ingress
        .find("const RETIRED_AT_INGRESS")
        .expect("retired-at-ingress list");
    let region = &ingress[declaration..];
    let end = region.find("];").expect("retired-at-ingress list end");
    let mut result = RouteSet::new();
    let mut rest = &region[..end];
    while let Some(position) = rest.find("(\"") {
        let after = &rest[position + 2..];
        let method_end = after.find('"').expect("retired method");
        let method = &after[..method_end];
        let path_start = after[method_end..].find("\"/").expect("retired path") + method_end + 1;
        let path_end = after[path_start..].find('"').expect("retired path end") + path_start;
        result.insert((method.to_owned(), after[path_start..path_end].to_owned()));
        rest = &after[path_end..];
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
