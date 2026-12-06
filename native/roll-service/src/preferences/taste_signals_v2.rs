//! Retired v2 Taste Bank signal verdict resources (#6284).
//!
//! No operations are documented: the route is unmounted and its handler is
//! gone. The empty fragment keeps the canonical OpenAPI builder compiling
//! until the module declaration can be removed after a `main` sync.

/// Empty OpenAPI fragment for the retired Taste Bank signal surface.
#[derive(utoipa::OpenApi)]
pub struct TasteSignalsV2Api;
