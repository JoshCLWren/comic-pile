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
//!
//! #7171 family comparison: the backtest also compares the feature-source
//! families — creator-only, tag-only, combined and personal-baseline —
//! on identical chronological folds (see `BacktestReport::families`). Each
//! family keeps the same train/validation/test row partition and is
//! restricted to its own evidence; every family selects its model on
//! validation only and reports that selection's untouched test
//! metrics. Tag-derived features carry their earliest tag assignment
//! time (`AffinityFeature::assigned_at`); the default run is the as-of
//! variant (a feature is visible in a row only when its tag was
//! assigned no later than that row's rating timestamp), and
//! `affinity_backtest_retrospective` / `predict_affinity_retrospective`
//! are the separately labelled retrospective analysis with every tag
//! assignment visible.

#![forbid(unsafe_code)]

mod engine;
mod metrics;
mod pooling;
pub use pooling::Pooling;
mod selection;

#[cfg(test)]
mod grouped_tests;
#[cfg(test)]
mod tests;

pub use engine::{predict_affinity, predict_affinity_retrospective};
/// Display rounding for legal ratings (nearest 0.5, deterministic half-up),
/// exposed for callers that must show a returned estimate on the same
/// half-step scale used by the held-out error report. This is a thin
/// delegation to the single production implementation in `metrics` — the
/// rounding logic is not duplicated here.
pub fn round_half_step(value: f64) -> f64 {
    metrics::round_half_step(value)
}
pub use selection::{affinity_backtest, affinity_backtest_retrospective};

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

/// One typed feature of an issue. `(namespace, stable_id)` is the identity;
/// `display_label` and `source` are provenance only.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct AffinityFeature {
    pub namespace: String,
    pub stable_id: String,
    pub display_label: String,
    pub source: String,
    /// Unix seconds of the earliest tag assignment that supplied this
    /// feature, or `None` for provider and metadata features. The
    /// as-of run hides a tag-derived feature in a row whose rating
    /// timestamp predates its assignment (#7171).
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
            assigned_at: None,
        }
    }

    /// Tag-derived feature with its earliest assignment time.
    pub fn new_tag(
        namespace: impl Into<String>,
        stable_id: impl Into<String>,
        display_label: impl Into<String>,
        source: impl Into<String>,
        assigned_at: Option<i64>,
    ) -> Self {
        Self {
            namespace: namespace.into().trim().to_string(),
            stable_id: stable_id.into().trim().to_string(),
            display_label: display_label.into(),
            source: source.into(),
            assigned_at,
        }
    }

    pub(crate) fn key(&self) -> (String, String) {
        (self.namespace.clone(), self.stable_id.clone())
    }

    pub(crate) fn usable(&self) -> bool {
        !self.namespace.trim().is_empty() && !self.stable_id.trim().is_empty()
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BacktestStatus {
    Completed,
    InsufficientHistory,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectedModel {
    PersonalMean,
    EqualNamespaces,
    /// Equal weights for semantic content namespaces, with mean pooling.
    SemanticMeanEqual,
    SingleNamespace(String),
    CreatorMeanRidge,
    CombinedMeanRidge,
    CombinedExtremaRidge,
    LearnedNamespaces,
    /// Too little history for chronological selection: shrunken effects
    /// with equal namespace coefficients, the regularized simple model.
    FallbackEqualNamespaces,
}

/// Feature-source family for the #7171 family comparison. Creator
/// evidence is `creator:*` namespaces; every other namespace is tag or
/// semantic content evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AffinityFamily {
    CreatorOnly,
    TagOnly,
    Combined,
    PersonalBaseline,
}

impl AffinityFamily {
    /// Whether a feature namespace may contribute evidence to this
    /// family. `PersonalBaseline` never contributes features.
    pub fn allows_namespace(&self, namespace: &str) -> bool {
        match self {
            Self::CreatorOnly => namespace.starts_with("creator:"),
            Self::TagOnly => !namespace.starts_with("creator:"),
            Self::Combined => true,
            Self::PersonalBaseline => false,
        }
    }
}

/// One feature family compared on identical chronological folds
/// (#7171): the family-restricted row partition, the model selected on
/// that family's validation only, and the untouched test metrics of
/// that selection.
#[derive(Debug, Clone, PartialEq)]
pub struct FamilyReport {
    pub family: AffinityFamily,
    pub status: BacktestStatus,
    pub model: SelectedModel,
    pub validation_mae: Option<f64>,
    pub validation_rmse: Option<f64>,
    pub validation_half_step_mae: Option<f64>,
    pub test_mae: Option<f64>,
    pub test_rmse: Option<f64>,
    pub test_half_step_mae: Option<f64>,
    pub validation_coverage: Option<f64>,
    pub test_coverage: Option<f64>,
    pub train_rows: usize,
    pub validation_rows: usize,
    pub test_rows: usize,
}

/// The four families in report order.
pub const AFFINITY_FAMILIES: [AffinityFamily; 4] = [
    AffinityFamily::CreatorOnly,
    AffinityFamily::TagOnly,
    AffinityFamily::Combined,
    AffinityFamily::PersonalBaseline,
];

impl FamilyReport {
    /// The typed insufficient-history report for one family.
    pub fn insufficient(family: AffinityFamily) -> Self {
        Self {
            family,
            status: BacktestStatus::InsufficientHistory,
            model: SelectedModel::FallbackEqualNamespaces,
            validation_mae: None,
            validation_rmse: None,
            validation_half_step_mae: None,
            test_mae: None,
            test_rmse: None,
            test_half_step_mae: None,
            validation_coverage: None,
            test_coverage: None,
            train_rows: 0,
            validation_rows: 0,
            test_rows: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BacktestReport {
    pub pooling: Pooling,
    pub series_grouped_pooling: Pooling,
    pub status: BacktestStatus,
    pub selected_model: SelectedModel,
    pub validation_mae: Option<f64>,
    pub validation_rmse: Option<f64>,
    /// Mean absolute error after rounding predictions and observed ratings
    /// half-up to the nearest 0.5 (the displayed scale), on validation.
    pub validation_half_step_mae: Option<f64>,
    pub test_mae: Option<f64>,
    pub test_rmse: Option<f64>,
    pub test_half_step_mae: Option<f64>,
    /// Fraction of held-out rows with at least one feature known from
    /// train; `None` when no held-out fold exists.
    pub validation_coverage: Option<f64>,
    pub test_coverage: Option<f64>,
    pub train_rows: usize,
    pub validation_rows: usize,
    pub test_rows: usize,
    pub usable_rows: usize,
    /// Per-family comparison on identical chronological folds
    /// (#7171): CreatorOnly, TagOnly, Combined and PersonalBaseline.
    pub families: Vec<FamilyReport>,
    /// Whether this report is the retrospective analysis (all tag
    /// assignments visible), as opposed to the as-of run (#7171).
    pub retrospective: bool,
    /// Series-grouped sensitivity check (#7023 slice 4): the same
    /// candidate selection on validation only, with wholly untouched
    /// test error, but folds are whole series (ordered by each series'
    /// first rating) so no series straddles train/validation/test. A
    /// large gap from the chronological fields above exposes
    /// run/team/era confounding; coefficients remain predictive
    /// associations, not causal importance. `InsufficientHistory`
    /// when fewer than three series groups can form folds.
    pub series_grouped_status: BacktestStatus,
    pub series_grouped_model: SelectedModel,
    pub series_grouped_validation_mae: Option<f64>,
    pub series_grouped_validation_rmse: Option<f64>,
    pub series_grouped_validation_half_step_mae: Option<f64>,
    pub series_grouped_test_mae: Option<f64>,
    pub series_grouped_test_rmse: Option<f64>,
    pub series_grouped_test_half_step_mae: Option<f64>,
    pub series_grouped_validation_coverage: Option<f64>,
    pub series_grouped_test_coverage: Option<f64>,
    pub series_grouped_train_rows: usize,
    pub series_grouped_validation_rows: usize,
    pub series_grouped_test_rows: usize,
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
    pub selected_model: SelectedModel,
    pub backtest: BacktestReport,
}

pub(crate) type FeatureKey = (String, String);
