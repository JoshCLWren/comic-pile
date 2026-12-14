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

// `build.rs` emits `for_each_mounted_route_family!` and
// `for_each_ingress_route_family!`, which invoke these callbacks once per
// family. The callbacks are defined and invoked here, so `#[path = "<file>"]`
// resolves against this directory (`src/routes/`) rather than the generated
// file in `OUT_DIR`: a shared Cargo target directory may hand this crate a
// generated file produced by another worktree, and it must still point at the
// sources of the worktree being compiled.
macro_rules! declare_route_family {
    ($family:ident, $file:literal) => {
        #[path = $file]
        pub(crate) mod $family;
    };
}

macro_rules! mount_route_family {
    ($family:ident, $file:literal, $router:ident) => {
        let $router = $family::mount($router);
    };
}

macro_rules! ingress_route_family {
    ($family:ident, $file:literal, $router:ident, $native_dispatch:ident) => {
        let $router = $family::ingress($router, $native_dispatch.clone());
    };
}

for_each_mounted_route_family!(declare_route_family);

#[allow(clippy::let_and_return)]
pub(crate) fn mount_all(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    for_each_mounted_route_family!(mount_route_family, router);
    router
}

#[allow(clippy::let_and_return)]
pub fn ingress_all<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    for_each_ingress_route_family!(ingress_route_family, router, native_dispatch);
    router
}
