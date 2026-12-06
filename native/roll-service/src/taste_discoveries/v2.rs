//! Retired v2 Taste Bank discovery resources (#6284).
//!
//! No operations are documented: the routes are unmounted and their handlers
//! are gone. The empty fragment keeps the canonical OpenAPI builder compiling
//! until the module declaration can be removed after a `main` sync.

/// Empty OpenAPI fragment for the retired Taste Bank discovery surface.
#[derive(utoipa::OpenApi)]
pub struct TasteDiscoveriesV2Api;
