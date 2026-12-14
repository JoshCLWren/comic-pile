//! Documentation-only registration for the ambient cover pool resource.

use super::{CoverPoolResponse, CoverRef};

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(cover_pool_documentation),
    components(schemas(CoverRef, CoverPoolResponse)),
    modifiers(&AmbientCoverPoolSecurityAddon)
)]
pub struct AmbientCoverPoolApi;

struct AmbientCoverPoolSecurityAddon;
impl utoipa::Modify for AmbientCoverPoolSecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "HTTPBearer",
                utoipa::openapi::security::SecurityScheme::Http(
                    utoipa::openapi::security::Http::new(
                        utoipa::openapi::security::HttpAuthScheme::Bearer,
                    ),
                ),
            );
        }
    }
}

#[utoipa::path(
    get,
    path = "/api/v2/ambientCovers",
    tag = "ambient",
    description = "Bounded, reader-owned cover reference pool: one compact stored cover reference per issue the viewer has read or rated, with distinct IDs and URLs.",
    params(
        ("limit" = Option<i64>, Query, description = "Maximum references per page (1-64)"),
        ("seed" = Option<u64>, Query, description = "Stable shuffle seed. Defaults to 0; must match the cursor when supplied."),
        ("page_token" = Option<String>, Query, description = "Opaque continuation cursor from an earlier page")
    ),
    responses(
        (status = 200, description = "Bounded page of owner-scoped cover references", body = CoverPoolResponse),
        (status = 400, description = "Invalid page token"),
        (status = 401, description = "Not authenticated"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn cover_pool_documentation() {}
