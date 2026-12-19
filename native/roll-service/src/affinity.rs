//! Unified personalized namespace affinity core (#7023, slice 1).
//!
//! Pure, deterministic statistical core shared by every feature producer:
//! creator-role namespaces now, semantic-tag and metadata namespaces in
//! follow-up slices (#7025). The core knows nothing about creators, tags or
//! SQL. It accepts one reader's deduplicated typed features per canonical
//! issue plus one authoritative rating per issue, fits shrunken per-entity
//! effects, learns nonnegative per-namespace coefficients with chronological
//! validation-based model selection, and predicts a target issue from its
//! own features. Persistence, feature loading and the API belong to later
//! slices; nothing here reads a database, a clock or the network.
//!
//! Identity is `(namespace, stable_id)` only. Display labels are provenance
//! for presentation and never identity: two namespaces may reuse a label
//! without merging, and a repeated identical feature votes once. Unknown
//! features are missing evidence, not zero taste: they are excluded from
//! pooling means and reported through coverage instead of being invented.

#![forbid(unsafe_code)]

mod engine;
mod groups;
mod interactions;
mod metrics;
mod pooling;
pub use pooling::Pooling;
mod report;
pub use report::*;
mod selection;

#[cfg(test)]
mod evidence_tests;
#[cfg(test)]
mod family_tests;
#[cfg(test)]
mod grouped_tests;
#[cfg(test)]
mod tests;

pub use engine::predict_affinity;
/// Display rounding for legal ratings (nearest 0.5, deterministic half-up),
/// exposed for callers that must show a returned estimate on the same
/// half-step scale used by the held-out error report. This is a thin
/// delegation to the single production implementation in `metrics` — the
/// rounding logic is not duplicated here.
pub fn round_half_step(value: f64) -> f64 {
    metrics::round_half_step(value)
}
pub use selection::affinity_backtest;

pub const MIN_RATING: f64 = 0.5;
pub const MAX_RATING: f64 = 5.0;
/// Default prediction for a successful owned-target lookup with no usable
/// evidence: exactly 3.5/5. It is a fallback, never a substitute for a
/// data-supported estimate.
pub const DEFAULT_ESTIMATE: f64 = 3.5;
/// Default per-entity shrinkage denominator offset (`n + k`). A generic
/// regularizer, not a taste weight: model quality does not depend on any
/// particular namespace being important.
pub const DEFAULT_SHRINKAGE: f64 = 8.0;
pub const DEFAULT_RIDGE: f64 = 1.0;
pub const DEFAULT_MIN_MATCHING_EVIDENCE: usize = 3;
/// Smallest history that can be split chronologically into train,
/// validation and test without empty sections.
pub const MIN_BACKTEST_ROWS: usize = 15;

#[derive(Debug, Clone, PartialEq)]
pub struct AffinityConfig {
    pub shrinkage: f64,
    pub ridge: f64,
    pub min_matching_evidence: usize,
    pub min_rating: f64,
    pub max_rating: f64,
}

impl Default for AffinityConfig {
    fn default() -> Self {
        Self {
            shrinkage: DEFAULT_SHRINKAGE,
            ridge: DEFAULT_RIDGE,
            min_matching_evidence: DEFAULT_MIN_MATCHING_EVIDENCE,
            min_rating: MIN_RATING,
            max_rating: MAX_RATING,
        }
    }
}

impl AffinityConfig {
    /// Replace non-finite or nonsensical knobs with defaults so a bad
    /// caller-supplied value can never produce NaN estimates.
    pub(crate) fn sanitized(&self) -> Self {
        let d = Self::default();
        Self {
            shrinkage: if self.shrinkage.is_finite() && self.shrinkage > 0.0 {
                self.shrinkage
            } else {
                d.shrinkage
            },
            ridge: if self.ridge.is_finite() && self.ridge >= 0.0 {
                self.ridge
            } else {
                d.ridge
            },
            min_matching_evidence: self.min_matching_evidence.max(1),
            min_rating: if self.min_rating.is_finite()
                && self.max_rating.is_finite()
                && self.min_rating < self.max_rating
            {
                self.min_rating
            } else {
                d.min_rating
            },
            max_rating: if self.min_rating.is_finite()
                && self.max_rating.is_finite()
                && self.min_rating < self.max_rating
            {
                self.max_rating
            } else {
                d.max_rating
            },
        }
    }
}

/// Which producers contributed one feature identity. A tag that resolves to
/// a provider feature is one identity with both flags, never two votes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FeatureOrigin {
    provider: bool,
    tag: bool,
}

impl FeatureOrigin {
    pub const PROVIDER: Self = Self {
        provider: true,
        tag: false,
    };
    pub const TAG: Self = Self {
        provider: false,
        tag: true,
    };

    pub fn is_provider(self) -> bool {
        self.provider
    }

    pub fn is_tag(self) -> bool {
        self.tag
    }

    pub fn merged(self, other: Self) -> Self {
        Self {
            provider: self.provider || other.provider,
            tag: self.tag || other.tag,
        }
    }

    /// Whether this identity belongs to the compared feature family.
    /// `Combined` admits everything and the personal baseline admits
    /// nothing (it is the mean-only family).
    pub fn admits(self, family: FeatureFamily) -> bool {
        match family {
            FeatureFamily::CreatorOnly => self.provider,
            FeatureFamily::TagOnly => self.tag,
            FeatureFamily::Combined => true,
            FeatureFamily::PersonalBaseline => false,
        }
    }
}

impl Default for FeatureOrigin {
    /// Untimestamped provider metadata is the historical default.
    fn default() -> Self {
        Self::PROVIDER
    }
}

/// One typed feature of an issue. `(namespace, stable_id)` is the identity;
/// `display_label` and `source` are provenance only.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct AffinityFeature {
    pub namespace: String,
    pub stable_id: String,
    pub display_label: String,
    pub source: String,
    /// Which producers contributed this identity (creator metadata, tags,
    /// or both after a proven-identity merge).
    pub origin: FeatureOrigin,
    /// Earliest tag assignment time (unix seconds) for a tag-supported
    /// identity; `None` for provider metadata, which is stable backfill
    /// without a trustworthy historical timestamp.
    pub assigned_at: Option<i64>,
}

impl AffinityFeature {
    pub fn new(
        namespace: impl Into<String>,
        stable_id: impl Into<String>,
        display_label: impl Into<String>,
        source: impl Into<String>,
    ) -> Self {
        Self {
            namespace: namespace.into().trim().to_string(),
            stable_id: stable_id.into().trim().to_string(),
            display_label: display_label.into(),
            source: source.into(),
            origin: FeatureOrigin::PROVIDER,
            assigned_at: None,
        }
    }

    /// A tag-derived feature: the assignment timestamp is preserved so the
    /// as-of-rating run can exclude tags assigned after the rating.
    pub fn from_tag(
        namespace: impl Into<String>,
        stable_id: impl Into<String>,
        display_label: impl Into<String>,
        source: impl Into<String>,
        assigned_at: i64,
    ) -> Self {
        Self {
            assigned_at: Some(assigned_at),
            origin: FeatureOrigin::TAG,
            ..Self::new(namespace, stable_id, display_label, source)
        }
    }

    pub fn with_origin(mut self, origin: FeatureOrigin) -> Self {
        self.origin = origin;
        self
    }

    pub(crate) fn key(&self) -> (String, String) {
        (self.namespace.clone(), self.stable_id.clone())
    }

    pub(crate) fn usable(&self) -> bool {
        !self.namespace.trim().is_empty() && !self.stable_id.trim().is_empty()
    }
}

/// Read/unread state of a canonical issue, used to stratify backtest errors
/// (#7171). Unknown statuses stay unknown instead of being assumed read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum IssueReadStatus {
    #[default]
    Unknown,
    Read,
    Unread,
}

impl IssueReadStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Read => "read",
            Self::Unread => "unread",
        }
    }
}

/// One canonical issue with its single authoritative rating and its
/// deduplicated-by-identity features. Rating timestamps drive the
/// chronological split; rows sharing a timestamp (and import batch, when
/// present) are never split across sections.
#[derive(Debug, Clone, PartialEq)]
pub struct RatedIssue {
    pub issue_id: String,
    pub rating: f64,
    pub rated_at: i64,
    pub batch_id: Option<String>,
    /// Series grouping key for the series-grouped sensitivity check;
    /// `None` (or blank) rows form singleton groups by issue.
    pub series_id: Option<String>,
    /// Read/unread state for stratified reporting.
    pub read_status: IssueReadStatus,
    pub features: Vec<AffinityFeature>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AffinityStatus {
    Ready,
    /// History exists but the target has no known features, or fewer than
    /// `min_matching_evidence` distinct matching rated issues.
    InsufficientEvidence,
    /// No usable rated history at all.
    InsufficientHistory,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NamespaceCoefficient {
    pub namespace: String,
    /// Learned predictive association, not confidence and not a percentage
    /// of enjoyment.
    pub coefficient: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FeatureContribution {
    pub namespace: String,
    pub stable_id: String,
    pub display_label: String,
    /// Shrunken deviation this entity adds in the reader's history.
    pub effect: f64,
    pub coefficient: f64,
    /// Signed share after namespace pooling, coefficient and rating bounds.
    pub contribution: f64,
    /// Historical rated issues that carried this feature identity.
    pub sample_size: usize,
    /// Shrinkage offset used when fitting this feature's effect.
    pub shrinkage: f64,
}

/// One namespace's target features summarized for a neutral response (#7172).
#[derive(Debug, Clone, PartialEq)]
pub struct FeatureGroup {
    /// Stable programmatic identity; never merged across namespaces.
    pub namespace: String,
    /// Human-readable label for this namespace.
    pub display_label: String,
    /// Distinct feature source provenance strings in this namespace.
    pub sources: Vec<String>,
    pub known_features: usize,
    pub total_features: usize,
    /// Known distinct features / total distinct features in this namespace.
    pub coverage: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AffinityPrediction {
    pub status: AffinityStatus,
    /// Clamped to the rating range; never rounded for storage (this core
    /// stores nothing). Always `Some` for an owned target: the learned
    /// estimate when evidence is adequate, otherwise the explicit
    /// `DEFAULT_ESTIMATE` (3.5) fallback.
    pub estimate: Option<f64>,
    pub personal_mean: Option<f64>,
    pub history_rows: usize,
    pub ignored_rows: usize,
    pub matching_evidence_issues: usize,
    pub known_feature_count: usize,
    pub target_feature_count: usize,
    /// Known distinct target features / all distinct target features.
    pub coverage: f64,
    pub matched_display_labels: Vec<String>,
    pub coefficients: Vec<NamespaceCoefficient>,
    pub contributions: Vec<FeatureContribution>,
    pub feature_groups: Vec<FeatureGroup>,
    pub selected_model: SelectedModel,
    /// Feature family used for this prediction (the backtest's
    /// validation-selected family, or `Combined` for the insufficient-
    /// history fallback).
    pub selected_family: FeatureFamily,
    pub backtest: BacktestReport,
}

pub(crate) type FeatureKey = (String, String);
