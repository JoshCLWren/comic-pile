//! Terminal hydration outcome vocabulary shared by the inline hydration paths.

use super::{ProviderFailure, ProviderUnavailableCategory};
use serde::Serialize;

/// Terminal, user-visible result of one synchronous ComicVine metadata
/// hydration attempt (#5840). The vocabulary is the one the frontend Retry
/// flow already renders; `persist_failed` is the only addition and falls
/// through to its generic failure copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MetadataHydrationOutcome {
    /// Credits and deep metadata are stored (freshly fetched, or the stored
    /// same-identity metadata was already complete and was reused).
    Complete,
    /// The provider answered and legitimately lists no creator credits.
    NoCredits,
    /// The issue has no confirmed ComicVine identity, or it changed while the
    /// provider call was in flight, so nothing was written.
    NotConfirmed,
    /// No usable provider credential is configured.
    ProviderNotConfigured,
    /// Transport failure, non-success envelope, or a non-throttle HTTP error.
    ProviderUnavailable,
    /// Provider throttle; see `retry_after_seconds`.
    RateLimited,
    /// The request-relative budget or the provider timeout was exhausted.
    Timeout,
    /// The provider answered with a payload that failed identity or shape
    /// validation. Nothing is stored.
    InvalidResponse,
    /// Local state could not be read or written: a pooled connection was
    /// unavailable, the identity lookup failed, or the fetched metadata could
    /// not be persisted. This outcome never claims the provider answered.
    PersistFailed,
}

/// Outcome plus the provider-requested delay before another explicit Retry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct MetadataHydration {
    pub outcome: MetadataHydrationOutcome,
    pub retry_after_seconds: Option<u32>,
    /// HTTP status ComicVine refused with (for example 420 or 429), when
    /// this attempt reached the provider and it answered with an error.
    pub provider_status: Option<u16>,
    /// Internal-only guard refusal marker, omitted from wire and schema.
    #[serde(skip)]
    pub(crate) refused: bool,
}

impl MetadataHydration {
    pub(crate) const fn of(outcome: MetadataHydrationOutcome) -> Self {
        Self {
            outcome,
            retry_after_seconds: None,
            provider_status: None,
            refused: false,
        }
    }

    /// Whether a fresh, truthful metadata state is now stored for the issue.
    pub const fn is_terminal_success(&self) -> bool {
        matches!(
            self.outcome,
            MetadataHydrationOutcome::Complete | MetadataHydrationOutcome::NoCredits
        )
    }
}

impl From<&ProviderFailure> for MetadataHydration {
    fn from(failure: &ProviderFailure) -> Self {
        match failure {
            ProviderFailure::ProviderNotConfigured => {
                Self::of(MetadataHydrationOutcome::ProviderNotConfigured)
            }
            ProviderFailure::ProviderUnavailable(category) => Self {
                outcome: MetadataHydrationOutcome::ProviderUnavailable,
                retry_after_seconds: None,
                provider_status: match category {
                    ProviderUnavailableCategory::HttpStatus { status } => Some(*status),
                    _ => None,
                },
                refused: false,
            },
            ProviderFailure::RateLimited {
                retry_after_seconds,
                status,
            } => Self {
                outcome: MetadataHydrationOutcome::RateLimited,
                retry_after_seconds: Some(*retry_after_seconds),
                provider_status: *status,
                refused: false,
            },
            ProviderFailure::Timeout => Self::of(MetadataHydrationOutcome::Timeout),
            ProviderFailure::InvalidResponse => Self::of(MetadataHydrationOutcome::InvalidResponse),
            ProviderFailure::PersistFailed => Self::of(MetadataHydrationOutcome::PersistFailed),
        }
    }
}
