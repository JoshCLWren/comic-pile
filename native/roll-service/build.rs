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

use std::{collections::BTreeMap, env, fs, path::Path};

/// One lexical token of a route-family source file. Comments, string and
/// char literals produce no tokens, so text inside them can never satisfy
/// a declaration check.
#[derive(Debug, PartialEq)]
enum Tok {
    Ident(String),
    Sym(char),
}

fn scan_string(chars: &[char], quote: usize) -> usize {
    let mut i = quote + 1;
    while i < chars.len() {
        match chars[i] {
            '\\' => i = (i + 2).min(chars.len()),
            '"' => return i + 1,
            _ => i += 1,
        }
    }
    chars.len()
}

/// End index of a raw (byte) string starting at `start`, when one does
/// start there: `r"..."`, `r#"..."#`, `br#"..."#`, and so on.
fn scan_raw_string(chars: &[char], start: usize) -> Option<usize> {
    let mut i = start;
    if chars.get(i) == Some(&'b') {
        i += 1;
    }
    if chars.get(i) != Some(&'r') {
        return None;
    }
    i += 1;
    let mut hashes = 0usize;
    while chars.get(i) == Some(&'#') {
        hashes += 1;
        i += 1;
    }
    if chars.get(i) != Some(&'"') {
        return None;
    }
    let mut j = i + 1;
    while j < chars.len() {
        if chars[j] == '"' {
            let mut k = j + 1;
            let mut seen = 0usize;
            while seen < hashes && chars.get(k) == Some(&'#') {
                seen += 1;
                k += 1;
            }
            if seen == hashes {
                return Some(k);
            }
            j = k;
        } else {
            j += 1;
        }
    }
    Some(chars.len())
}

/// End index of a char literal starting at `start` (`'x'`, `'\n'`,
/// `'{'`), or `None` when the tick opens a lifetime (`'a`, `'static`).
fn scan_char_literal(chars: &[char], start: usize) -> Option<usize> {
    if chars.get(start + 1) == Some(&'\\') {
        let mut j = start + 1;
        while j < chars.len() {
            match chars[j] {
                '\\' => j += 2,
                '\'' => return Some(j + 1),
                _ => j += 1,
            }
        }
        None
    } else if chars.get(start + 2) == Some(&'\'')
        && chars.get(start + 1).is_some_and(|c| *c != '\'')
    {
        Some(start + 3)
    } else {
        None
    }
}

fn tokenize(source: &str) -> Vec<Tok> {
    let chars: Vec<char> = source.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            // Rust block comments nest.
            let mut depth = 1usize;
            i += 2;
            while i < chars.len() && depth > 0 {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if let Some(end) = scan_raw_string(&chars, i) {
            i = end;
            continue;
        }
        if c == '"' {
            i = scan_string(&chars, i);
            continue;
        }
        if c == 'b' && chars.get(i + 1) == Some(&'"') {
            i = scan_string(&chars, i + 1);
            continue;
        }
        if c == '\'' {
            match scan_char_literal(&chars, i) {
                Some(end) => i = end,
                None => i += 1,
            }
            continue;
        }
        // Raw identifier `r#name` (a raw string was ruled out above).
        if c == 'r'
            && chars.get(i + 1) == Some(&'#')
            && chars
                .get(i + 2)
                .is_some_and(|next| *next == '_' || next.is_alphabetic())
        {
            let start = i + 2;
            let mut j = start;
            while j < chars.len() && (chars[j] == '_' || chars[j].is_alphanumeric()) {
                j += 1;
            }
            toks.push(Tok::Ident(chars[start..j].iter().collect()));
            i = j;
            continue;
        }
        if c == '_' || c.is_alphabetic() {
            let start = i;
            while i < chars.len() && (chars[i] == '_' || chars[i].is_alphanumeric()) {
                i += 1;
            }
            toks.push(Tok::Ident(chars[start..i].iter().collect()));
            continue;
        }
        toks.push(Tok::Sym(c));
        i += 1;
    }
    toks
}

/// True only when `name` is declared as a top-level `pub`/`pub(crate)`
/// function in `source`.
///
/// A line-prefix scan is not enough: an unindented nested item or a
/// `pub fn mount` inside a block comment is flush-left but is not a
/// top-level declaration the parent routes module can call. So the
/// source is tokenized Rust-aware -- comments (nested block comments
/// included), string/raw-string literals and char literals contribute
/// no tokens -- and only a `pub [ ( crate ) ] fn name (|<` token
/// sequence at brace/paren/bracket depth zero counts. Private
/// declarations, nested declarations (any indentation) and similarly
/// named helpers (`pub fn ingress_dispatches_...`) never count.
fn declares_fn(source: &str, name: &str) -> bool {
    let toks = tokenize(source);
    let ident_at = |index: usize| -> Option<&str> {
        match toks.get(index) {
            Some(Tok::Ident(word)) => Some(word.as_str()),
            _ => None,
        }
    };
    let sym_at = |index: usize, expected: char| -> bool {
        matches!(toks.get(index), Some(Tok::Sym(c)) if *c == expected)
    };
    let (mut brace, mut paren, mut bracket) = (0i32, 0i32, 0i32);
    for (index, tok) in toks.iter().enumerate() {
        match tok {
            Tok::Sym('{') => brace += 1,
            Tok::Sym('}') => brace = (brace - 1).max(0),
            Tok::Sym('(') => paren += 1,
            Tok::Sym(')') => paren = (paren - 1).max(0),
            Tok::Sym('[') => bracket += 1,
            Tok::Sym(']') => bracket = (bracket - 1).max(0),
            Tok::Ident(word) if word == "pub" && brace == 0 && paren == 0 && bracket == 0 => {
                let followed = |args: usize, after: usize| {
                    ident_at(after) == Some(name) && (sym_at(args, '(') || sym_at(args, '<'))
                };
                // pub fn name ( | <
                if ident_at(index + 1) == Some("fn") && followed(index + 3, index + 2) {
                    return true;
                }
                // pub ( crate ) fn name ( | <
                if sym_at(index + 1, '(')
                    && ident_at(index + 2) == Some("crate")
                    && sym_at(index + 3, ')')
                    && ident_at(index + 4) == Some("fn")
                    && followed(index + 6, index + 5)
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn is_ascii_ident(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().enumerate().all(|(index, byte)| {
            if index == 0 {
                byte == b'_' || byte.is_ascii_alphabetic()
            } else {
                byte == b'_' || byte.is_ascii_alphanumeric()
            }
        })
}

/// True when `family` (a file stem under `src/routes/`) can be emitted
/// verbatim as a Rust module identifier.
///
/// This is a deliberately narrower contract than Rust's full identifier
/// grammar, and the build fails loudly outside it instead of emitting a
/// broken `mod` declaration: stems must be plain ASCII identifiers
/// (`[A-Za-z_][A-Za-z0-9_]*`) or a raw identifier `r#<ascii ident>`
/// (so `r#type`, a keyword that is only usable raw, is accepted and
/// generated verbatim), never a lone `_`, and never a keyword/reserved
/// word or `self`/`Self`/`super`/`crate` unless spelled raw (the four
/// path keywords cannot be raw either). Non-ASCII stems Rust would
/// accept under its Unicode XID grammar (for example `café`) are
/// rejected by this contract: every family in this repository is ASCII,
/// and a std-only build script cannot borrow the compiler's XID tables
/// portably. Unicode-aware `char::is_alphabetic` must not be used
/// here: it admits characters that are not Rust identifier starts.
fn is_valid_family_name(family: &str) -> bool {
    if let Some(inner) = family.strip_prefix("r#") {
        return is_ascii_ident(inner)
            && inner != "_"
            && !matches!(inner, "self" | "Self" | "super" | "crate");
    }
    if !is_ascii_ident(family) || family == "_" {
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

/// The semantic Rust module name for `family`: the identifier Rust
/// actually registers, i.e. with any raw-identifier `r#` prefix
/// stripped. Emitting both `foo` and `r#foo` therefore declares the
/// same module twice and fails compilation, even though each stem
/// passes `is_valid_family_name` on its own. Uniqueness is checked on
/// exactly this normalized name -- and on nothing coarser: Rust
/// identifiers are case-sensitive and `_foo` is not `foo`, so `Foo`
/// and `foo`, or `foo` and `_foo`, remain legitimately distinct
/// modules and are never rejected here. (This ASCII-only contract
/// also leaves no Unicode-normalization twins to consider, and
/// duplicate stems from a repeated `.rs` suffix, e.g. `foo.rs.rs`,
/// normalize to the same name and are rejected by the same check.)
/// Generation otherwise emits `family` verbatim, because a raw
/// keyword family such as `r#type` needs its `r#` to be usable.
fn normalized_family_name(family: &str) -> &str {
    family.strip_prefix("r#").unwrap_or(family)
}

fn main() {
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
                declares_fn(&source, "mount"),
                "route family {} must declare a top-level \
                 `pub(crate) fn mount`",
                path.display()
            );
            // The Vercel ingress delegates to that router (#6754); a family
            // ingress allowlist would be a second registry that can drift.
            assert!(
                !declares_fn(&source, "ingress"),
                "route family {} declares a top-level `ingress` registration; \
                 the Vercel ingress delegates to the application router \
                 (#6754), so register the route in `mount` only",
                path.display()
            );
            // OpenAPI registration is optional: a family that owns no documented
            // operations declares no `openapi` fn. When present it must be a real
            // top-level declaration so the generated merge never calls a comment.
            let has_openapi = declares_fn(&source, "openapi");
            // A mounted operation that intentionally stays out of the canonical
            // v2 contract is exempted by the family that owns it, so the
            // decision is co-located with the handler instead of a central skip
            // list. Optional, exactly like `openapi`.
            let has_undocumented = declares_fn(&source, "undocumented_v2_paths");
            // Same-path families self-register their retained v1 / unversioned
            // contract the same way, via a `same_path_openapi` fn, so
            // `same_path_openapi.rs` never hand-lists a merge again.
            let has_same_path_openapi = declares_fn(&source, "same_path_openapi");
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
