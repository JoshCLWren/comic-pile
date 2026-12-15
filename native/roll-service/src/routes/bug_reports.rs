//! Route registration for the `bug_reports` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5718: canonical AIP-133 Create; the browser posts here with no
        // trailing slash and no custom-method alias. #5956 retired the
        // `/api/bug-reports/` and `/api/v1/bug-reports/` aliases.
        .route("/api/v2/bugReports", post(bug_reports_create::create_v2))
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    crate::bug_reports_create::bug_reports_v2_openapi()
}
