//! Backtest report types for the affinity core (#7023, #7171).

use super::Pooling;

/// Feature-source family compared on identical folds (#7171). The
/// personal baseline is the mean-only model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FeatureFamily {
    PersonalBaseline,
    CreatorOnly,
    TagOnly,
    Combined,
}

impl FeatureFamily {
    pub const ALL: [Self; 4] = [
        Self::PersonalBaseline,
        Self::CreatorOnly,
        Self::TagOnly,
        Self::Combined,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::PersonalBaseline => "personal_baseline",
            Self::CreatorOnly => "creator_only",
            Self::TagOnly => "tag_only",
            Self::Combined => "combined",
        }
    }

    /// Deterministic tie-break across families. On an exact validation-MAE
    /// tie a feature family beats the degenerate mean-only baseline (it
    /// explains held-out rows at equal error); among feature families the
    /// established creator signal comes first so tags must strictly earn
    /// their place.
    pub(crate) fn parsimony_rank(self) -> usize {
        match self {
            Self::CreatorOnly => 0,
            Self::TagOnly => 1,
            Self::Combined => 2,
            Self::PersonalBaseline => 3,
        }
    }
}

/// How tag assignment timestamps are treated in a backtest run (#7171).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagTiming {
    /// Every loaded tag assignment counts, including tags assigned after
    /// the rating they describe. Descriptive only: it can leak a later
    /// subjective judgment into an earlier rating.
    Retrospective,
    /// A tag counts for one rating only when it was assigned at or before
    /// that rating's timestamp. Provider metadata has no reliable
    /// historical timestamp, so it remains a stable backfill in this run:
    /// the label says so instead of pretending otherwise.
    AsOfRating,
}

impl TagTiming {
    pub fn label(self) -> &'static str {
        match self {
            Self::Retrospective => "retrospective",
            Self::AsOfRating => "as_of_rating_tags_provider_metadata_retrospective",
        }
    }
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
    /// All provider-family namespaces (creators, characters, teams, arcs).
    ProviderMeanRidge,
    /// All tag-family namespaces.
    TagMeanRidge,
    /// Provider-family namespaces under signed-extrema pooling.
    CreatorExtremaRidge,
    /// Tag-family namespaces under signed-extrema pooling.
    TagExtremaRidge,
    /// Combined model plus the bounded creator-by-tag interaction columns.
    CombinedInteractionRidge,
    LearnedNamespaces,
    /// Too little history for chronological selection: shrunken effects
    /// with equal namespace coefficients, the regularized simple model.
    FallbackEqualNamespaces,
}

impl SelectedModel {
    /// Structural complexity used only to break exact validation-MAE ties
    /// in favor of the simpler model.
    pub(crate) fn complexity(&self) -> usize {
        match self {
            Self::PersonalMean => 0,
            Self::SemanticMeanEqual | Self::EqualNamespaces | Self::FallbackEqualNamespaces => 1,
            Self::SingleNamespace(_) => 2,
            Self::CreatorMeanRidge
            | Self::TagMeanRidge
            | Self::ProviderMeanRidge
            | Self::LearnedNamespaces
            | Self::CombinedMeanRidge
            | Self::CombinedExtremaRidge
            | Self::CreatorExtremaRidge
            | Self::TagExtremaRidge => 3,
            Self::CombinedInteractionRidge => 4,
        }
    }
}

/// One family's paired backtest outcome. Only the candidate selected on
/// validation contributes `test_*`: the test fold is never used to choose.
#[derive(Debug, Clone, PartialEq)]
pub struct FamilyBacktest {
    pub family: FeatureFamily,
    pub status: BacktestStatus,
    pub pooling: Pooling,
    pub selected_model: SelectedModel,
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
    /// Distinct feature identities the family's fit actually saw in train.
    pub train_feature_identities: usize,
    /// Bounded creator-by-tag interaction columns evaluated (0 when the
    /// support gate declined to expand).
    pub interaction_pairs: usize,
    /// Held-out error split by evidence availability, namespace and
    /// read/unread status.
    pub strata: Vec<FamilyStratum>,
}

/// One stratified slice of a family's held-out error (#7171).
#[derive(Debug, Clone, PartialEq)]
pub struct FamilyStratum {
    pub dimension: StratumDimension,
    pub value: String,
    pub validation_rows: usize,
    pub validation_mae: Option<f64>,
    pub test_rows: usize,
    pub test_mae: Option<f64>,
    pub test_rmse: Option<f64>,
    pub test_coverage: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StratumDimension {
    EvidenceAvailability,
    Namespace,
    ReadStatus,
}

impl StratumDimension {
    pub fn label(self) -> &'static str {
        match self {
            Self::EvidenceAvailability => "evidence",
            Self::Namespace => "namespace",
            Self::ReadStatus => "read_status",
        }
    }
}

/// One paired comparison: the same folds and the same held-out rows for
/// every family, so differences are attributable to features, not splits.
#[derive(Debug, Clone, PartialEq)]
pub struct FamilyComparison {
    pub timing: TagTiming,
    pub status: BacktestStatus,
    pub selected_family: FeatureFamily,
    pub families: Vec<FamilyBacktest>,
}

impl FamilyComparison {
    pub(crate) fn insufficient(timing: TagTiming) -> Self {
        Self {
            timing,
            status: BacktestStatus::InsufficientHistory,
            selected_family: FeatureFamily::Combined,
            families: Vec::new(),
        }
    }
}

/// Where correlated runs or tag/creator overlap could make the held-out
/// numbers optimistic or pessimistic (#7171).
#[derive(Debug, Clone, PartialEq)]
pub struct ConfoundingReport {
    /// Series appearing in more than one chronological fold.
    pub straddling_series: usize,
    /// Rows belonging to those series.
    pub straddling_rows: usize,
    /// Held-out rows considered by the chronological comparison.
    pub held_out_rows: usize,
    /// Held-out rows whose train fit knows both a creator and a tag feature.
    pub held_out_rows_with_creator_and_tag_evidence: usize,
    /// Distinct history identities supported by both creator metadata and a
    /// proven tag (one vote, but shared attribution).
    pub merged_identity_features: usize,
    /// Series-grouped test MAE minus chronological test MAE for the
    /// validation-selected family. A positive gap is the inflation a
    /// straddling series can create in the chronological number.
    pub series_grouped_minus_chronological_test_mae: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BacktestReport {
    pub pooling: Pooling,
    pub series_grouped_pooling: Pooling,
    pub status: BacktestStatus,
    pub selected_model: SelectedModel,
    /// Feature family whose validation-selected candidate produced every
    /// primary chronological metric below.
    pub selected_family: FeatureFamily,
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
    /// Paired comparison on the chronological folds, all tag assignments
    /// included (descriptive; can leak later tags into earlier ratings).
    pub retrospective: FamilyComparison,
    /// The same identical folds, counting a tag only when it was assigned
    /// before the rating. Provider metadata remains stable backfill, as the
    /// timing label records.
    pub as_of_rating: FamilyComparison,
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
    pub series_grouped_selected_family: FeatureFamily,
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
    /// Per-family paired results on the series-grouped folds.
    pub series_grouped_families: FamilyComparison,
    pub confounding: ConfoundingReport,
}
