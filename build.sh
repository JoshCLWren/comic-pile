#!/usr/bin/env bash
# Production Vercel Rust build guard for the unified Cargo workspace.
#
# Invoked by @vercel/rust without any vercel.json config: packages/rust/src/index.ts
# calls runUserScripts(workPath) -> @vercel/build-utils runShellScript("build.sh")
# before compileCargoBinary, once per native function declared under "builds".
# Verified against @vercel/rust source on 2026-11-17 (no external build-command
# setting is required). build.sh and check-rust-workspace-lock.mjs are committed
# at the repo root and are not excluded by .vercelignore.
#
# The script proves that the root ingress package and the roll-service member
# resolve one locked graph, then compiles the single Vercel binary through the
# root Cargo.lock. COMICPILE_EXPECTED_LOCK_SHA256 makes the build script fail if
# Cargo mutates the lockfile while resolving the production binary.
set -Eeuo pipefail

workspace_root="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
readonly workspace_root
cd "$workspace_root"

command -v cargo >/dev/null || {
  echo "cargo is required for the Vercel Rust workspace build" >&2
  exit 1
}
command -v node >/dev/null || {
  echo "node is required for the Vercel Rust workspace lock check" >&2
  exit 1
}

printf '%s\n' "Production Rust toolchain:"
cargo --version
rustc --version --verbose

lock_sha256="$(node check-rust-workspace-lock.mjs --lock-sha256)"
readonly lock_sha256
export COMICPILE_EXPECTED_LOCK_SHA256="$lock_sha256"
printf 'Canonical Cargo.lock SHA-256: %s\n' "$lock_sha256"

# @vercel/rust compiles the function again after this script. Outside Vercel's
# build image (VERCEL_BUILD_IMAGE unset: the GitHub prebuilt deploy) it runs
# `cargo zigbuild --target x86_64-unknown-linux-gnu --bin native_api --release`
# into target/x86_64-unknown-linux-gnu/, so a host `cargo build` here was a full,
# discarded second compile (~7 minutes). Build the identical target here so the
# builder's own invocation is a fingerprint-level no-op.
if [[ -z "${VERCEL_BUILD_IMAGE:-}" ]]; then
  command -v cargo-zigbuild >/dev/null || {
    echo "cargo-zigbuild is required for the prebuilt Vercel Rust build" >&2
    exit 1
  }
  cargo zigbuild --release --locked --target x86_64-unknown-linux-gnu \
    --package comicpile-vercel-native --bin native_api
else
  cargo build --release --locked --package comicpile-vercel-native --bin native_api
fi
