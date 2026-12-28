//! Route registration for the `metron_facts` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). Adding a family needs no shared registration edit:
//! `build.rs` derives the declarations from `src/routes/`.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.merge(metron_facts::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    crate::metron_facts::contract_routes().into_openapi()
}
