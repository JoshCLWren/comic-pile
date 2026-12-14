//! Derive the routes module-tree registration from the files present in
//! `src/routes/`.
//!
//! Adding a route family means adding one file under `src/routes/`; this build
//! script derives the `mod` declarations and the `mount_all`/`ingress_all`
//! registration lists from the files present there. `src/routes/mod.rs` never
//! needs editing, so parallel family work cannot collide on a shared
//! registration list (issue #6895).
//!
//! The generated file is written into `OUT_DIR` and included by
//! `src/routes/mod.rs` via `include!(env!("ROUTES_GENERATED_SRC"))`. Module
//! paths use `#[path]` with absolute paths so `mod` declarations resolve to
//! `src/routes/` regardless of where the generated file lives.
//!
//! Build scripts conventionally abort the build on failure; the repo's
//! build-script convention allows expect/unwrap here (see the root build.rs).
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::{env, fs, path::Path};

/// True only when `name` is declared as a top-level `pub`/`pub(crate)`
/// function in `source`.
///
/// Comments, private or nested declarations, and similarly named helpers
/// (`fn ingress_dispatches_...`) must not count: the parent routes module
/// invokes `{family}::mount`/`ingress`, so the declaration has to be
/// visible from there, and top-level items are flush-left. The identifier
/// also has to be complete and followed immediately by the argument list
/// or generic parameters.
fn declares_fn(source: &str, name: &str) -> bool {
    source.lines().any(|line| {
        let Some(rest) = line
            .strip_prefix("pub(crate) fn ")
            .or_else(|| line.strip_prefix("pub fn "))
        else {
            return false;
        };
        let Some(rest) = rest.strip_prefix(name) else {
            return false;
        };
        rest.starts_with('(') || rest.starts_with('<')
    })
}

/// True when `family` (a file stem under `src/routes/`) can be emitted
/// verbatim as a Rust module identifier. Anything else (`bad-name`, a
/// leading digit, a keyword, a lone `_`) would generate invalid Rust, so
/// the build fails loudly instead of emitting a broken `mod` declaration.
fn is_valid_family_name(family: &str) -> bool {
    let mut chars = family.chars();
    match chars.next() {
        Some(first) if first == '_' || first.is_alphabetic() => {}
        _ => return false,
    }
    if family == "_" || !chars.all(|c| c == '_' || c.is_alphanumeric()) {
        return false;
    }
    !matches!(
        family,
        "as" | "break"
            | "const"
            | "continue"
            | "crate"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
            | "async"
            | "await"
            | "dyn"
            | "abstract"
            | "become"
            | "box"
            | "do"
            | "final"
            | "macro"
            | "override"
            | "priv"
            | "typeof"
            | "unsized"
            | "virtual"
            | "yield"
            | "try"
            | "union"
    )
}

fn main() {
    let routes_dir = Path::new("src/routes");
    let crate_root =
        env::current_dir().expect("Cargo sets the current directory to the crate root");
    let mut families: Vec<(String, String, bool)> = fs::read_dir(routes_dir)
        .expect("read src/routes directory")
        .filter_map(|entry| {
            let entry = entry.expect("read an entry in src/routes");
            let file_name = entry.file_name();
            let name = file_name.to_string_lossy().to_string();
            if !name.ends_with(".rs") || name == "mod.rs" {
                return None;
            }
            let family = name.trim_end_matches(".rs").to_string();
            let path = crate_root.join(routes_dir).join(&name);
            assert!(
                is_valid_family_name(&family),
                "route family file {} has stem `{family}`, which is not a \
                 valid Rust module identifier",
                path.display()
            );
            let source = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
            // Every family mounts inner-router routes. Not every family exposes
            // a separate Vercel ingress allowlist, so `ingress` is optional but
            // must be declared exactly, never inferred from a comment/helper.
            assert!(
                declares_fn(&source, "mount"),
                "route family {} must declare a top-level \
                 `pub(crate) fn mount`",
                path.display()
            );
            let has_ingress = declares_fn(&source, "ingress");
            let path = path
                .to_string_lossy()
                .replace('\\', "\\\\")
                .replace('"', "\\\"");
            Some((family, path, has_ingress))
        })
        .collect();
    families.sort_by(|a, b| a.0.cmp(&b.0));

    let out_dir = env::var("OUT_DIR").expect("Cargo sets OUT_DIR for build scripts");
    let dest = Path::new(&out_dir).join("routes_generated.rs");

    let mut out = String::new();
    out.push_str("// Generated by native/roll-service/build.rs. Do not edit by hand.\n");
    out.push_str(
        "// Re-run the build (any change under src/routes/ triggers it) to regenerate.\n\n",
    );
    for (family, path, _) in &families {
        out.push_str(&format!("#[path = \"{path}\"]\npub(crate) mod {family};\n"));
    }
    out.push('\n');
    out.push_str("#[allow(clippy::let_and_return)]\n");
    out.push_str(
        "pub(crate) fn mount_all(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {\n",
    );
    for (family, _, _) in &families {
        out.push_str(&format!("    let router = {family}::mount(router);\n"));
    }
    out.push_str("    router\n}\n\n");
    out.push_str("#[allow(clippy::let_and_return)]\n");
    out.push_str("pub fn ingress_all<D, T>(router: Router, native_dispatch: D) -> Router\n");
    out.push_str("where\n");
    out.push_str("    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,\n");
    out.push_str("    T: 'static,\n");
    out.push_str("{\n");
    for (family, _, has_ingress) in &families {
        if !*has_ingress {
            continue;
        }
        out.push_str(&format!(
            "    let router = {family}::ingress(router, native_dispatch.clone());\n"
        ));
    }
    out.push_str("    router\n}\n");

    fs::write(&dest, out).expect("write routes_generated.rs");
    println!("cargo:rustc-env=ROUTES_GENERATED_SRC={}", dest.display());
    println!("cargo:rerun-if-changed=src/routes");
}
