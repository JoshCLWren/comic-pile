//! Per-family route registration.
//!
//! Each family file owns its inner-router routes (`mount`), its Vercel
//! ingress allowlist routes (`ingress`), its OpenAPI registration (`openapi`)
//! and any intentional mounted-but-undocumented v2 exemptions
//! (`undocumented_v2_paths`), so adding or changing a route edits only that
//! family file and never a shared registry. Only a brand-new family
//! adds a file under the routes directory; the `mod` declarations and the
//! `mount_all`/`ingress_all` registrations are derived at build time from the
//! files present there (see `build.rs`), so parallel family work never collides
//! on a shared registration list (issue #6895).

use crate::*;

include!(env!("ROUTES_GENERATED_SRC"));
