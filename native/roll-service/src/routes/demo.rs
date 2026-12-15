//! Route registration for the `demo` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.route("/api/v2/demo-roll", get(demo::read_demo_roll))
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::demo::read_demo_roll_documentation,),
    components(schemas(crate::demo::DemoRoll,))
)]
struct DemoDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <DemoDoc as utoipa::OpenApi>::openapi()
}
