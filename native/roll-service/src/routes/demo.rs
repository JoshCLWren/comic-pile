//! Route registration for the `demo` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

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
