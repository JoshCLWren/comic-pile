//! Derive the crate-root module tree from the files present in `src/`.
//!
//! This extends the routes derivation in `build.rs` (which scans
//! `src/routes/`) to the crate root: adding a top-level module means
//! adding its file under `src/`, and `lib.rs` never needs editing for a
//! new module. The generated file holds only module names and
//! visibilities, wrapped in a `macro_rules!` callback that `lib.rs`
//! defines and invokes, so each plain `mod` resolves against `src/`
//! even when `OUT_DIR` is shared across worktrees (the same reasoning
//! as `src/routes/mod.rs`; plain `mod`, not `#[path]`, so that
//! `<name>.rs` files keep resolving their submodules under
//! `<name>/`).
//!
//! Visibility is the one property a file name cannot express, so the
//! few non-`pub` modules are listed here: a future non-`pub` module adds
//! one name to the matching list -- still no `lib.rs` edit. Test-only
//! modules are hand-declared in `lib.rs` because `#[cfg(test)]` cannot
//! ride the generated callback, and `#[path]`-included submodule files
//! are excluded so they are never declared (and compiled) twice.

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::Path,
};

/// Modules that are `pub(crate)` at the crate root.
const PUB_CRATE_MODULES: &[&str] = &[
    "issue_cover",
    "pool_reason",
    "python_text",
    "reading_preview_eval",
    "reading_snapshot_sql",
    "roll_tag_filter_query",
];

/// Modules that are private at the crate root.
const PRIVATE_MODULES: &[&str] = &["preview_validation", "request_timeout"];

/// Files under `src/` that are not crate-root modules: submodule files
/// pulled in with `#[path]` by their parent (declaring them at the root
/// would compile a second, divergent copy) and the `#[cfg(test)]`
/// modules hand-declared in `lib.rs`.
const EXCLUDED_MODULES: &[&str] = &[
    "issue_alias_offers",   // `issue_mutation::issue_alias_offers`
    "lib_tests",            // `crate::tests` (cfg(test), declared in lib.rs)
    "reader_context_tests", // `reader_context::tests`
    "roll_contract_tests",  // cfg(test), declared in lib.rs
    // cfg(test) archive-read guard (#7585), declared in lib.rs
    "metadata_json_archive_read_guard",
];

/// The visibility `lib.rs` must emit for `name` (empty means private).
fn module_visibility(name: &str) -> &'static str {
    if PUB_CRATE_MODULES.contains(&name) {
        "pub(crate)"
    } else if PRIVATE_MODULES.contains(&name) {
        ""
    } else {
        "pub"
    }
}

pub(crate) fn generate_top_level_modules(out_dir: &Path) {
    let src_dir = Path::new("src");
    let crate_root =
        env::current_dir().expect("Cargo sets the current directory to the crate root");
    let entries: Vec<_> = fs::read_dir(src_dir)
        .expect("read src directory")
        .collect::<Result<Vec<_>, _>>()
        .expect("read an entry in src");

    // Top-level module names found so far.
    let mut modules: BTreeSet<String> = BTreeSet::new();
    // Files first, so `<name>.rs` wins over a `<name>/` submodule
    // directory (the directory only contributes submodule files).
    for entry in &entries {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let file_name = path
            .file_name()
            .expect("a src entry has a file name")
            .to_string_lossy()
            .to_string();
        let Some(stem) = file_name.strip_suffix(".rs") else {
            continue;
        };
        if matches!(stem, "lib" | "main") || EXCLUDED_MODULES.contains(&stem) {
            continue;
        }
        assert!(
            super::is_valid_family_name(stem),
            "top-level module file {} has stem `{stem}`, which is not a \
             valid Rust module identifier under the ASCII/r#ASCII \
             family-name contract (see is_valid_family_name in build.rs)",
            crate_root.join(src_dir).join(&file_name).display()
        );
        modules.insert(stem.to_string());
    }
    // Directory modules: only `<name>/mod.rs` qualifies. Submodule-only
    // directories and `src/bin/` have no `mod.rs` and are ignored.
    for entry in &entries {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = path
            .file_name()
            .expect("a src entry has a file name")
            .to_string_lossy()
            .to_string();
        if modules.contains(&name) || EXCLUDED_MODULES.contains(&name.as_str()) {
            continue;
        }
        if !path.join("mod.rs").exists() {
            continue;
        }
        assert!(
            super::is_valid_family_name(&name),
            "top-level module directory {} has name `{name}`, which is not \
             a valid Rust module identifier under the ASCII/r#ASCII \
             family-name contract (see is_valid_family_name in build.rs)",
            crate_root.join(src_dir).join(&name).display()
        );
        modules.insert(name);
    }

    // Reject semantic duplicates before emitting anything, exactly as
    // the routes derivation does: `foo` and `r#foo` are one module.
    let mut seen_normalized: BTreeMap<&str, &str> = BTreeMap::new();
    for name in &modules {
        let normalized = super::normalized_family_name(name);
        if let Some(previous) = seen_normalized.get(normalized) {
            panic!(
                "top-level module files with names `{previous}` and `{name}` \
                 both normalize to the same Rust module identifier \
                 `{normalized}`; generating both would emit the module \
                 twice. Rename or remove one of the module files"
            );
        }
        seen_normalized.insert(normalized, name.as_str());
    }

    let dest = out_dir.join("modules_generated.rs");
    let mut out = String::new();
    out.push_str(
        "// Generated by native/roll-service/build_module_scan.rs. Do not edit by hand.\n",
    );
    out.push_str("// Re-run the build (any change under src/ triggers it) to regenerate.\n");
    out.push_str("// lib.rs expands this macro in place, so module resolution anchors\n");
    out.push_str("// at src/ and a shared OUT_DIR from another worktree cannot redirect it.\n\n");
    out.push_str("macro_rules! for_each_top_level_module {\n    ($callback:ident) => {\n");
    for name in &modules {
        out.push_str(&format!(
            "        $callback!({}, {name});\n",
            module_visibility(name)
        ));
    }
    out.push_str("    };\n}\n");

    fs::write(&dest, out).expect("write modules_generated.rs");
    // No rustc-env export: `lib.rs` includes via `env!("OUT_DIR")`, which
    // cargo always sets. (An exported variable would go missing whenever
    // a shared target directory reuses a build-script run produced
    // before this derivation existed.)
    println!("cargo:rerun-if-changed=src");
}
