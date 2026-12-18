//! Public liveness endpoint and build identity.

use axum::{Extension, Json};
use serde::Serialize;
use std::sync::OnceLock;
use utoipa::ToSchema;

use crate::ingress::BuildInfo;

static RUNTIME_BUILD_INFO: OnceLock<BuildInfo> = OnceLock::new();

fn fallback_build_info() -> BuildInfo {
    BuildInfo {
        revision: option_env!("COMICPILE_SOURCE_REVISION").unwrap_or("unknown"),
        compiler: option_env!("COMICPILE_COMPILER").unwrap_or("unknown"),
        lock_sha256: option_env!("COMICPILE_LOCK_SHA256").unwrap_or("unknown"),
        package: env!("CARGO_PKG_NAME"),
        version: env!("CARGO_PKG_VERSION"),
    }
}

/// Record the process build identity for health responses served by the inner router.
pub fn set_build_info(build_info: BuildInfo) {
    let _ = RUNTIME_BUILD_INFO.set(build_info);
}

fn active_build_info() -> BuildInfo {
    RUNTIME_BUILD_INFO
        .get()
        .copied()
        .unwrap_or_else(fallback_build_info)
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct HealthBuild {
    pub revision: &'static str,
    pub compiler: &'static str,
    pub lock_sha256: &'static str,
    pub package: &'static str,
    pub version: &'static str,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct HealthProcess {
    pub executable: Option<String>,
    pub os: &'static str,
    pub arch: &'static str,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct HealthResponse {
    pub status: &'static str,
    pub runtime: &'static str,
    pub service: &'static str,
    pub build: HealthBuild,
    pub process: HealthProcess,
}

pub fn health_payload(build_info: BuildInfo) -> HealthResponse {
    HealthResponse {
        status: "ok",
        runtime: "rust",
        service: "roll",
        build: HealthBuild {
            revision: build_info.revision,
            compiler: build_info.compiler,
            lock_sha256: build_info.lock_sha256,
            package: build_info.package,
            version: build_info.version,
        },
        process: HealthProcess {
            executable: std::env::current_exe().ok().and_then(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            }),
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
        },
    }
}

/// Public liveness and build identity probe.
#[utoipa::path(
    get,
    path = "/api/v2/health",
    tag = "health",
    responses((status = 200, description = "Service liveness and build identity", body = HealthResponse))
)]
pub async fn read_health(build_info: Option<Extension<BuildInfo>>) -> Json<HealthResponse> {
    let build_info = build_info.map_or_else(active_build_info, |Extension(info)| info);
    Json(health_payload(build_info))
}

/// Mounts the public health probe from its annotated handler (#6765).
pub(crate) fn contract_routes<S>() -> utoipa_axum::router::OpenApiRouter<S>
where
    S: Clone + Send + Sync + 'static,
{
    utoipa_axum::router::OpenApiRouter::new().routes(utoipa_axum::routes!(read_health))
}

#[cfg(test)]
mod tests {
    use super::{contract_routes, health_payload, read_health};
    use crate::ingress::BuildInfo;

    fn sample_build() -> BuildInfo {
        BuildInfo {
            revision: "rev",
            compiler: "rustc test",
            lock_sha256: "0".repeat(64).leak(),
            package: "comicpile-roll-service",
            version: "0.0.0-test",
        }
    }

    #[tokio::test]
    async fn health_payload_preserves_public_shape() {
        let payload = serde_json::to_value(read_health(None).await.0).unwrap();
        assert_eq!(payload["status"], "ok");
        assert_eq!(payload["runtime"], "rust");
        assert_eq!(payload["service"], "roll");
        assert!(payload["build"]["revision"].is_string());
        assert!(payload["process"]["os"].is_string());
    }

    #[test]
    fn contract_is_registered_from_the_handler() {
        let doc = serde_json::to_value(contract_routes::<()>().into_openapi()).unwrap();
        let op = &doc["paths"]["/api/v2/health"]["get"];
        assert_eq!(op["operationId"], "read_health");
        assert!(op.get("security").is_none());
        assert_eq!(doc["paths"].as_object().unwrap().len(), 1);
    }

    #[test]
    fn payload_uses_supplied_build_info() {
        let payload = health_payload(sample_build());
        assert_eq!(payload.build.revision, "rev");
        assert_eq!(payload.build.package, "comicpile-roll-service");
    }
}
