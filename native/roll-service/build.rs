//! Derive the routes module-tree registration from the files present in
//! `src/routes/`.
//!
//! Adding a route family means adding one file under `src/routes/`; this build
//! script derives the `mod` declarations and the `mount_all` registration
//! list from the files present there, and aggregates each
//! family's optional `openapi` registration and `undocumented_v2_paths`
//! exemption declarations. An operation intentionally kept out of the
//! canonical v2 contract is exempted by the family that owns it instead of by
//! a central skip list. `src/routes/mod.rs`
//! never needs editing, so parallel family work cannot collide on a shared
//! registration list (issue #6895). The Vercel ingress delegates to that one
//! router (#6754), so a family that declares a second, per-family `ingress`
//! registration fails the build.
//!
//! The generated file is written into `OUT_DIR` and included by
//! `src/routes/mod.rs` via `include!(env!("ROUTES_GENERATED_SRC"))`. It holds
//! only family names and their file names relative to `src/routes/`, wrapped
//! in `macro_rules!` callbacks that `mod.rs` invokes. The `mod` declarations
//! are therefore expanded in `mod.rs`, so `#[path = "<family>.rs"]` resolves
//! against that file's directory, never against the generated file's
//! `OUT_DIR` or an absolute checkout path. That matters because this
//! workstation shares one Cargo target directory across worktrees: a
//! generated file from another checkout must still resolve to the current
//! worktree's sources.
//!
//! Build scripts conventionally abort the build on failure; the repo's
//! build-script convention allows expect/unwrap here (see the root build.rs).
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod build_module_scan;

use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};

mod build_route_scan;
use build_route_scan::{is_valid_family_name, normalized_family_name};

fn main() {
    generate_test_suites();
    let routes_dir = Path::new("src/routes");
    let crate_root =
        env::current_dir().expect("Cargo sets the current directory to the crate root");
    let mut families: Vec<(String, String, bool, bool, bool)> = fs::read_dir(routes_dir)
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
                 valid Rust module identifier under the ASCII/r#ASCII \
                 family-name contract (see is_valid_family_name)",
                path.display()
            );
            let source = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
            // Every family mounts its routes into the one application router.
            assert!(
                build_route_scan::declares_fn(&source, "mount"),
                "route family {} must declare a top-level \
                 `pub(crate) fn mount`",
                path.display()
            );
            // The Vercel ingress delegates to that router (#6754); a family
            // ingress allowlist would be a second registry that can drift.
            assert!(
                !build_route_scan::declares_fn(&source, "ingress"),
                "route family {} declares a top-level `ingress` registration; \
                 the Vercel ingress delegates to the application router \
                 (#6754), so register the route in `mount` only",
                path.display()
            );
            // OpenAPI registration is optional: a family that owns no documented
            // operations declares no `openapi` fn. When present it must be a real
            // top-level declaration so the generated merge never calls a comment.
            let has_openapi = build_route_scan::declares_fn(&source, "openapi");
            // A mounted operation that intentionally stays out of the canonical
            // v2 contract is exempted by the family that owns it, so the
            // decision is co-located with the handler instead of a central skip
            // list. Optional, exactly like `openapi`.
            let has_undocumented = build_route_scan::declares_fn(&source, "undocumented_v2_paths");
            // Same-path families self-register their retained v1 / unversioned
            // contract the same way, via a `same_path_openapi` fn, so
            // `same_path_openapi.rs` never hand-lists a merge again.
            let has_same_path_openapi = build_route_scan::declares_fn(&source, "same_path_openapi");
            // Only the file name is emitted. It is resolved by `mod.rs`
            // relative to `src/routes/`, so it must never grow a checkout
            // prefix.
            let file = name.replace('\\', "\\\\").replace('"', "\\\"");
            Some((
                family,
                file,
                has_openapi,
                has_undocumented,
                has_same_path_openapi,
            ))
        })
        .collect();
    families.sort_by(|a, b| a.0.cmp(&b.0));

    // Reject semantic duplicates before emitting any `mod` line: two
    // family files whose stems normalize to the same Rust module
    // identifier (see `normalized_family_name`) would generate the
    // same `pub(crate) mod` twice.
    let mut seen_normalized: BTreeMap<&str, &str> = BTreeMap::new();
    for (family, _, _, _, _) in &families {
        let normalized = normalized_family_name(family);
        if let Some(previous) = seen_normalized.get(normalized) {
            panic!(
                "route family files with stems `{previous}` and `{family}` both \
                 normalize to the same Rust module identifier `{normalized}`; a \
                 raw `r#` prefix (or a repeated `.rs` suffix) does not create a \
                 distinct module, so generating both would emit the module \
                 twice. Rename or remove one of the family files"
            );
        }
        seen_normalized.insert(normalized, family.as_str());
    }

    let out_dir = env::var("OUT_DIR").expect("Cargo sets OUT_DIR for build scripts");
    let dest = Path::new(&out_dir).join("routes_generated.rs");

    let mut out = String::new();
    out.push_str("// Generated by native/roll-service/build.rs. Do not edit by hand.\n");
    out.push_str("// Re-run the build (any change under src/routes/ triggers it) to regenerate.\n");
    out.push_str("// Every path below is relative to src/routes/: mod.rs expands these macros,\n");
    out.push_str("// so a shared OUT_DIR from another worktree cannot redirect them.\n\n");
    out.push_str(
        "macro_rules! for_each_mounted_route_family {\n    ($callback:ident $(, $arg:ident)*) => {\n",
    );
    for (family, file, _, _, _) in &families {
        out.push_str(&format!(
            "        $callback!({family}, \"{file}\" $(, $arg)*);\n"
        ));
    }
    out.push_str("    };\n}\n\n");
    // The OpenAPI aggregate and the v2 exemption aggregate are emitted here,
    // beside the registration macros, and reference the family modules by
    // identifier. `mod.rs` declares those modules through the callbacks above,
    // so these function bodies resolve against the compiling worktree's
    // sources even when OUT_DIR is shared. Adding or exempting an operation
    // still touches only the owning family file.
    out.push_str("#[allow(clippy::let_and_return)]\n");
    out.push_str("pub(crate) fn openapi_all() -> utoipa::openapi::OpenApi {\n");
    out.push_str("    let mut doc = utoipa::openapi::OpenApi::default();\n");
    for (family, _, has_openapi, _, _) in &families {
        if !*has_openapi {
            continue;
        }
        out.push_str(&format!("    doc = doc.merge_from({family}::openapi());\n"));
    }
    out.push_str("    doc\n}\n\n");
    // Same-path families self-register their retained contracts exactly like
    // the v2 families self-register via `openapi_all()`. The aggregate merges
    // each declaring family's `same_path_openapi()`, so adding a same-path
    // family touches only that family's file and never a central merge list.
    out.push_str("pub(crate) fn same_path_openapi_all() -> utoipa::openapi::OpenApi {\n");
    out.push_str("    let mut doc = utoipa::openapi::OpenApi::default();\n");
    for (family, _, _, _, has_same_path_openapi) in &families {
        if !*has_same_path_openapi {
            continue;
        }
        out.push_str(&format!(
            "    doc = doc.merge_from({family}::same_path_openapi());\n"
        ));
    }
    out.push_str("    doc\n}\n\n");
    out.push_str("#[cfg(test)]\n#[allow(unused_mut)]\n");
    out.push_str(
        "pub(crate) fn undocumented_v2_paths_all() -> ::std::collections::BTreeSet<&'static str> {\n",
    );
    out.push_str("    let mut paths = ::std::collections::BTreeSet::new();\n");
    for (family, _, _, has_undocumented, _) in &families {
        if !*has_undocumented {
            continue;
        }
        out.push_str(&format!(
            "    paths.extend({family}::undocumented_v2_paths());\n"
        ));
    }
    out.push_str("    paths\n}\n");

    fs::write(&dest, out).expect("write routes_generated.rs");
    println!("cargo:rustc-env=ROUTES_GENERATED_SRC={}", dest.display());
    println!("cargo:rerun-if-changed=src/routes");

    // The same directory-scan derivation for crate-root modules (see
    // build_module_scan.rs): `lib.rs` includes the generated list, so
    // adding a module file under `src/` needs no edit there.
    build_module_scan::generate_top_level_modules(Path::new(&out_dir));
}

/// Gather `tests/*.rs` into a few test programs (one program per file meant
/// linking about 200 of them). A file is assigned by a hash of its name, so a
/// new test is picked up without editing any shared list.
fn generate_test_suites() {
    const SUITES: u32 = 8;
    // The guard tests run this script outside Cargo, where the variable is unset.
    let Some(manifest) = env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from) else {
        return;
    };
    let tests = manifest.join("tests");
    println!("cargo:rerun-if-changed=tests");
    let Ok(entries) = fs::read_dir(&tests) else {
        return; // A build from sources without tests has nothing to gather.
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()? != "rs" {
                return None;
            }
            Some(path.file_stem()?.to_str()?.to_owned())
        })
        .collect();
    names.sort();
    let generated = tests.join("suites").join("generated");
    fs::create_dir_all(&generated).expect("create the generated suite directory");
    for suite in 0..SUITES {
        let mut out = String::new();
        for name in &names {
            let hash = name.bytes().fold(2_166_136_261_u32, |hash, byte| {
                (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
            });
            if hash % SUITES == suite {
                out.push_str(&format!("#[path = \"../../{name}.rs\"]\nmod {name};\n"));
            }
        }
        let file = generated.join(format!("suite_{suite}.rs"));
        if fs::read_to_string(&file).ok().as_deref() != Some(out.as_str()) {
            fs::write(&file, out).expect("write a generated suite");
        }
    }
}
