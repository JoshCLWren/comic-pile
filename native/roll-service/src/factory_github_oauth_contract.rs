use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FactoryGithubSessionResponse {
    pub authenticated: bool,
    pub login: String,
    pub github_id: String,
    pub expires_at: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FactoryGithubDispatchResponse {
    pub result: String,
    pub request_id: Option<String>,
    pub run_id: Option<u64>,
    pub run_url: Option<String>,
    pub exit_code: i32,
    pub scheduler_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FactoryGithubCommandRequest {
    pub operation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(flatten)]
    pub extra: std::collections::BTreeMap<String, Value>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CallbackParams {
    /// OAuth authorization code from GitHub.
    #[serde(default)]
    pub code: Option<String>,
    /// Opaque OAuth state nonce echoed by GitHub.
    #[serde(default)]
    pub state: Option<String>,
    /// OAuth provider error code.
    #[serde(default)]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use crate::factory_github_oauth::{
        allowed, github_provider_error_code, oauth_failure_stage, CALLBACK_URL, PAGES_ORIGIN,
    };
    use crate::ApiError;

    #[test]
    fn callback_error_diagnostics_never_emit_untrusted_provider_text() {
        assert_eq!(
            oauth_failure_stage(&ApiError::Unauthorized("Missing OAuth state cookie".into())),
            "oauth_cookie_missing"
        );
        assert_eq!(
            oauth_failure_stage(&ApiError::Unauthorized("OAuth state mismatch".into())),
            "oauth_state_mismatch"
        );
        assert_eq!(
            github_provider_error_code("incorrect_client_credentials"),
            "incorrect_client_credentials"
        );
        assert_eq!(
            github_provider_error_code("untrusted_code_with_secret"),
            "other_provider_error"
        );
    }

    #[test]
    fn admin_allowlist_uses_immutable_github_ids_and_fails_closed() {
        assert!(allowed(4_014_199, ""));
        assert!(allowed(123, "123,456"));
        assert!(!allowed(123, "123,malformed"));
        assert!(!allowed(123, "123,,456"));
        assert!(!allowed(124, "123,456"));
        assert!(!allowed(12, "123,456"));
    }

    #[test]
    fn oauth_callback_is_exact_and_hosted_origin_is_pinned() {
        assert_eq!(
            CALLBACK_URL,
            "https://comic-pile.vercel.app/api/v2/factory/github/callback"
        );
        assert_eq!(PAGES_ORIGIN, "https://joshclwren.github.io");
    }
}
