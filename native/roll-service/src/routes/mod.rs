//! Per-family route registration.
//!
//! Each family file owns its routes (`mount`) in the single application route
//! registry, so adding or changing a route edits only that family file and
//! never a shared registry. Only a brand-new family adds a file under the
//! routes directory; the `mod` declarations and the `mount_all` registration
//! are derived at build time from the files present there (see `build.rs`), so
//! parallel family work never collides on a shared registration list (issue
//! #6895). The Vercel ingress (`crate::ingress`) delegates `/api/*` requests to
//! the router built here (#6754); there is no second, per-family ingress
//! registry.

use crate::*;

include!(env!("ROUTES_GENERATED_SRC"));
