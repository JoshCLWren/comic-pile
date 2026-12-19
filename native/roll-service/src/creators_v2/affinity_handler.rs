//! Exact-issue affinity operation (#7023 slice 3, #6763 pattern).
//!
//! `GET /api/v2/issues/{issue_id}/affinity` returns the pure core's
//! personalized estimate for one owned issue: typed status, signed
//! per-feature contributions, learned namespace coefficients, evidence
//! counts and coverage, plus the chronological backtest summary.
//!
//! Why a separate bounded operation instead of embedding the prediction
//! in `/api/v2/creators/summaries` (the issue's preferred shape if
//! compatible): summaries loads a candidate-thread scope for the
//! requested creator keys, while affinity must fit on the reader's
//! whole rated history. Embedding would either fit the wrong subset or
//! force a rated-history load into every summaries call. This operation
//! loads only the scoped rated-plus-target population (see
//! `affinity_loading::scoped`) and makes no writes.
//!
//! Ownership/error semantics: unauthenticated requests get the shared
//! 401 from the claims extractor; an issue the reader does not own (or
//! that does not exist) gets the same 404 shape for both cases, so
//! existence of other readers' issues never leaks. Sparse history is a
//! typed 200 outcome (`insufficient_history` / `insufficient_evidence`
//! with the explicit 3.5 default estimate), never a 500 or a default rating.

use super::affinity_feature_group::FeatureGroupDto;
use super::affinity_loading::load_creator_affinity_input;
use super::{not_found, resolve_user_id};
use crate::{
    affinity::{
        AffinityConfig, AffinityPrediction, AffinityStatus, BacktestReport, BacktestStatus,
        ConfoundingReport, FamilyBacktest, FamilyComparison, FamilyStratum, FeatureContribution,
        NamespaceCoefficient, Pooling, SelectedModel, StratumDimension,
    },
    auth::VerifiedAccessClaims,
    ApiError, AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Serialize;
use std::sync::Arc;
use utoipa::ToSchema;

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct NamespaceCoefficientDto {
    pub namespace: String,
    /// Learned predictive association, not confidence.
    pub coefficient: f64,
}

impl From<&NamespaceCoefficient> for NamespaceCoefficientDto {
    fn from(value: &NamespaceCoefficient) -> Self {
        Self {
            namespace: value.namespace.clone(),
            coefficient: value.coefficient,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct FeatureContributionDto {
    pub namespace: String,
    pub stable_id: String,
    pub display_label: String,
    pub effect: f64,
    pub coefficient: f64,
    pub contribution: f64,
    pub sample_size: i64,
    pub shrinkage: f64,
}

impl From<&FeatureContribution> for FeatureContributionDto {
    fn from(value: &FeatureContribution) -> Self {
        Self {
            namespace: value.namespace.clone(),
            stable_id: value.stable_id.clone(),
            display_label: value.display_label.clone(),
            effect: value.effect,
            coefficient: value.coefficient,
            contribution: value.contribution,
            sample_size: count(value.sample_size),
            shrinkage: value.shrinkage,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct FamilyStratumDto {
    pub dimension: String,
    pub value: String,
    pub validation_rows: i64,
    pub validation_mae: Option<f64>,
    pub test_rows: i64,
    pub test_mae: Option<f64>,
    pub test_rmse: Option<f64>,
    pub test_coverage: f64,
}

impl From<&FamilyStratum> for FamilyStratumDto {
    fn from(value: &FamilyStratum) -> Self {
        Self {
            dimension: match value.dimension {
                StratumDimension::EvidenceAvailability => "evidence",
                StratumDimension::Namespace => "namespace",
                StratumDimension::ReadStatus => "read_status",
            }
            .to_string(),
            value: value.value.clone(),
            validation_rows: count(value.validation_rows),
            validation_mae: value.validation_mae,
            test_rows: count(value.test_rows),
            test_mae: value.test_mae,
            test_rmse: value.test_rmse,
            test_coverage: value.test_coverage,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct FamilyBacktestDto {
    pub family: String,
    pub status: String,
    pub pooling: String,
    pub model: String,
    pub validation_mae: Option<f64>,
    pub validation_rmse: Option<f64>,
    pub validation_half_step_mae: Option<f64>,
    pub test_mae: Option<f64>,
    pub test_rmse: Option<f64>,
    pub test_half_step_mae: Option<f64>,
    pub validation_coverage: Option<f64>,
    pub test_coverage: Option<f64>,
    pub train_rows: i64,
    pub validation_rows: i64,
    pub test_rows: i64,
    pub train_feature_identities: i64,
    pub interaction_pairs: i64,
    pub strata: Vec<FamilyStratumDto>,
}

impl From<&FamilyBacktest> for FamilyBacktestDto {
    fn from(value: &FamilyBacktest) -> Self {
        Self {
            family: value.family.label().to_string(),
            status: backtest_status_str(value.status).to_string(),
            pooling: match value.pooling {
                Pooling::Mean => "mean",
                Pooling::TopPositive => "top_positive",
                Pooling::TopNegative => "top_negative",
                Pooling::SignedExtrema => "signed_extrema",
                Pooling::EvidenceWeighted => "evidence_weighted",
            }
            .to_string(),
            model: model_fields(&value.selected_model).0.to_string(),
            validation_mae: value.validation_mae,
            validation_rmse: value.validation_rmse,
            validation_half_step_mae: value.validation_half_step_mae,
            test_mae: value.test_mae,
            test_rmse: value.test_rmse,
            test_half_step_mae: value.test_half_step_mae,
            validation_coverage: value.validation_coverage,
            test_coverage: value.test_coverage,
            train_rows: count(value.train_rows),
            validation_rows: count(value.validation_rows),
            test_rows: count(value.test_rows),
            train_feature_identities: count(value.train_feature_identities),
            interaction_pairs: count(value.interaction_pairs),
            strata: value.strata.iter().map(FamilyStratumDto::from).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct FamilyComparisonDto {
    pub timing: String,
    pub status: String,
    pub selected_family: String,
    pub families: Vec<FamilyBacktestDto>,
}

impl From<&FamilyComparison> for FamilyComparisonDto {
    fn from(value: &FamilyComparison) -> Self {
        Self {
            timing: value.timing.label().to_string(),
            status: backtest_status_str(value.status).to_string(),
            selected_family: value.selected_family.label().to_string(),
            families: value.families.iter().map(FamilyBacktestDto::from).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct ConfoundingReportDto {
    pub straddling_series: i64,
    pub straddling_rows: i64,
    pub held_out_rows: i64,
    pub held_out_rows_with_creator_and_tag_evidence: i64,
    pub merged_identity_features: i64,
    pub series_grouped_minus_chronological_test_mae: Option<f64>,
}

impl From<&ConfoundingReport> for ConfoundingReportDto {
    fn from(value: &ConfoundingReport) -> Self {
        Self {
            straddling_series: count(value.straddling_series),
            straddling_rows: count(value.straddling_rows),
            held_out_rows: count(value.held_out_rows),
            held_out_rows_with_creator_and_tag_evidence: count(
                value.held_out_rows_with_creator_and_tag_evidence,
            ),
            merged_identity_features: count(value.merged_identity_features),
            series_grouped_minus_chronological_test_mae: value
                .series_grouped_minus_chronological_test_mae,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SeriesGroupedBacktestDto {
    pub status: String,
    pub model: String,
    #[schema(required)]
    pub single_namespace: Option<String>,
    #[schema(required)]
    pub validation_mae: Option<f64>,
    #[schema(required)]
    pub validation_rmse: Option<f64>,
    #[schema(required)]
    pub validation_half_step_mae: Option<f64>,
    #[schema(required)]
    pub validation_coverage: Option<f64>,
    #[schema(required)]
    pub test_mae: Option<f64>,
    #[schema(required)]
    pub test_rmse: Option<f64>,
    #[schema(required)]
    pub test_half_step_mae: Option<f64>,
    #[schema(required)]
    pub test_coverage: Option<f64>,
    pub train_rows: i64,
    pub validation_rows: i64,
    pub test_rows: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct BacktestDto {
    pub status: String,
    pub model: String,
    #[schema(required)]
    pub single_namespace: Option<String>,
    #[schema(required)]
    pub validation_mae: Option<f64>,
    #[schema(required)]
    pub validation_rmse: Option<f64>,
    #[schema(required)]
    pub validation_half_step_mae: Option<f64>,
    #[schema(required)]
    pub validation_coverage: Option<f64>,
    #[schema(required)]
    pub test_mae: Option<f64>,
    #[schema(required)]
    pub test_rmse: Option<f64>,
    #[schema(required)]
    pub test_half_step_mae: Option<f64>,
    #[schema(required)]
    pub test_coverage: Option<f64>,
    pub train_rows: i64,
    pub validation_rows: i64,
    pub test_rows: i64,
    pub usable_rows: i64,
    pub series_grouped: SeriesGroupedBacktestDto,
    pub retrospective: FamilyComparisonDto,
    pub as_of_rating: FamilyComparisonDto,
    pub series_grouped_families: FamilyComparisonDto,
    pub confounding: ConfoundingReportDto,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct IssueAffinityResponse {
    /// Canonical owned issue id (a suppressed duplicate resolves here).
    pub issue_id: i64,
    /// `ready`, `insufficient_evidence` or `insufficient_history`.
    pub status: String,
    /// Always present for an owned target: the learned estimate when
    /// evidence is adequate, otherwise the explicit 3.5 default.
    #[schema(required)]
    pub estimate: f64,
    #[schema(required)]
    pub personal_mean: Option<f64>,
    pub model: String,
    #[schema(required)]
    pub single_namespace: Option<String>,
    pub history_rows: i64,
    pub ignored_rows: i64,
    pub matching_evidence_issues: i64,
    pub known_feature_count: i64,
    pub target_feature_count: i64,
    pub coverage: f64,
    pub matched_display_labels: Vec<String>,
    pub coefficients: Vec<NamespaceCoefficientDto>,
    pub contributions: Vec<FeatureContributionDto>,
    pub feature_groups: Vec<FeatureGroupDto>,
    pub backtest: BacktestDto,
}

fn count(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn status_str(status: AffinityStatus) -> &'static str {
    match status {
        AffinityStatus::Ready => "ready",
        AffinityStatus::InsufficientEvidence => "insufficient_evidence",
        AffinityStatus::InsufficientHistory => "insufficient_history",
    }
}

fn backtest_status_str(status: BacktestStatus) -> &'static str {
    match status {
        BacktestStatus::Completed => "completed",
        BacktestStatus::InsufficientHistory => "insufficient_history",
    }
}

fn model_fields(model: &SelectedModel) -> (&'static str, Option<String>) {
    match model {
        SelectedModel::CreatorMeanRidge => ("creator_mean_ridge", None),
        SelectedModel::CombinedMeanRidge => ("combined_mean_ridge", None),
        SelectedModel::CombinedExtremaRidge => ("combined_extrema_ridge", None),
        SelectedModel::ProviderMeanRidge => ("provider_mean_ridge", None),
        SelectedModel::TagMeanRidge => ("tag_mean_ridge", None),
        SelectedModel::CreatorExtremaRidge => ("creator_extrema_ridge", None),
        SelectedModel::TagExtremaRidge => ("tag_extrema_ridge", None),
        SelectedModel::CombinedInteractionRidge => ("combined_interaction_ridge", None),
        SelectedModel::SemanticMeanEqual => ("semantic_mean_equal", None),
        SelectedModel::PersonalMean => ("personal_mean", None),
        SelectedModel::EqualNamespaces => ("equal_namespaces", None),
        SelectedModel::SingleNamespace(ns) => ("single_namespace", Some(ns.clone())),
        SelectedModel::LearnedNamespaces => ("learned_namespaces", None),
        SelectedModel::FallbackEqualNamespaces => ("fallback_equal_namespaces", None),
    }
}

fn backtest_dto(report: &BacktestReport) -> BacktestDto {
    let (model, single_namespace) = model_fields(&report.selected_model);
    let (grouped_model, grouped_namespace) = model_fields(&report.series_grouped_model);
    BacktestDto {
        status: backtest_status_str(report.status).to_string(),
        model: model.to_string(),
        single_namespace,
        validation_mae: report.validation_mae,
        validation_rmse: report.validation_rmse,
        validation_half_step_mae: report.validation_half_step_mae,
        validation_coverage: report.validation_coverage,
        test_mae: report.test_mae,
        test_rmse: report.test_rmse,
        test_half_step_mae: report.test_half_step_mae,
        test_coverage: report.test_coverage,
        train_rows: count(report.train_rows),
        validation_rows: count(report.validation_rows),
        test_rows: count(report.test_rows),
        usable_rows: count(report.usable_rows),
        series_grouped: SeriesGroupedBacktestDto {
            status: backtest_status_str(report.series_grouped_status).to_string(),
            model: grouped_model.to_string(),
            single_namespace: grouped_namespace,
            validation_mae: report.series_grouped_validation_mae,
            validation_rmse: report.series_grouped_validation_rmse,
            validation_half_step_mae: report.series_grouped_validation_half_step_mae,
            validation_coverage: report.series_grouped_validation_coverage,
            test_mae: report.series_grouped_test_mae,
            test_rmse: report.series_grouped_test_rmse,
            test_half_step_mae: report.series_grouped_test_half_step_mae,
            test_coverage: report.series_grouped_test_coverage,
            train_rows: count(report.series_grouped_train_rows),
            validation_rows: count(report.series_grouped_validation_rows),
            test_rows: count(report.series_grouped_test_rows),
        },
        retrospective: FamilyComparisonDto::from(&report.retrospective),
        as_of_rating: FamilyComparisonDto::from(&report.as_of_rating),
        series_grouped_families: FamilyComparisonDto::from(&report.series_grouped_families),
        confounding: ConfoundingReportDto::from(&report.confounding),
    }
}

fn response_dto(issue_id: i64, prediction: &AffinityPrediction) -> IssueAffinityResponse {
    let (model, single_namespace) = model_fields(&prediction.selected_model);
    IssueAffinityResponse {
        issue_id,
        status: status_str(prediction.status).to_string(),
        estimate: prediction
            .estimate
            .unwrap_or(crate::affinity::DEFAULT_ESTIMATE),
        personal_mean: prediction.personal_mean,
        model: model.to_string(),
        single_namespace,
        history_rows: count(prediction.history_rows),
        ignored_rows: count(prediction.ignored_rows),
        matching_evidence_issues: count(prediction.matching_evidence_issues),
        known_feature_count: count(prediction.known_feature_count),
        target_feature_count: count(prediction.target_feature_count),
        coverage: prediction.coverage,
        matched_display_labels: prediction.matched_display_labels.clone(),
        coefficients: prediction.coefficients.iter().map(From::from).collect(),
        contributions: prediction.contributions.iter().map(From::from).collect(),
        feature_groups: prediction.feature_groups.iter().map(From::from).collect(),
        backtest: backtest_dto(&prediction.backtest),
    }
}

/// Personalized affinity estimate for one exact owned issue.
#[utoipa::path(get, path = "/api/v2/issues/{issue_id}/affinity", tag = "issues", operation_id = "issue_affinity",
    params(("issue_id" = i32, Path, description = "Owned issue id (int4)")) ,
    responses((status = 200, description = "Affinity prediction (typed insufficient states included)", body = IssueAffinityResponse),
        (status = 400, description = "Invalid issue id"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Issue not found in your library"),
        (status = 422, description = "Affinity history exceeds supported bounds")),
    security(("HTTPBearer" = [])))]
pub async fn get_issue_affinity(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    Path(issue_id): Path<i32>,
) -> Result<Json<IssueAffinityResponse>, ApiError> {
    let user_id = resolve_user_id(&state, &claims).await?;
    let input = load_creator_affinity_input(&state, user_id, i64::from(issue_id)).await?;
    if !input.target_owned {
        return Err(not_found("issue not found in your library"));
    }
    let canonical_id = input
        .target_issue_id
        .parse::<i64>()
        .unwrap_or(i64::from(issue_id));
    let prediction = input.predict(AffinityConfig::default());
    Ok(Json(response_dto(canonical_id, &prediction)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_and_status_encoding_is_stable() {
        assert_eq!(status_str(AffinityStatus::Ready), "ready");
        assert_eq!(
            status_str(AffinityStatus::InsufficientEvidence),
            "insufficient_evidence"
        );
        assert_eq!(
            status_str(AffinityStatus::InsufficientHistory),
            "insufficient_history"
        );
        assert_eq!(
            model_fields(&SelectedModel::SingleNamespace("creator:writer".into())),
            ("single_namespace", Some("creator:writer".to_string()))
        );
        assert_eq!(
            model_fields(&SelectedModel::FallbackEqualNamespaces),
            ("fallback_equal_namespaces", None)
        );
        for (model, name) in [
            (SelectedModel::CreatorMeanRidge, "creator_mean_ridge"),
            (SelectedModel::CombinedMeanRidge, "combined_mean_ridge"),
            (
                SelectedModel::CombinedExtremaRidge,
                "combined_extrema_ridge",
            ),
            (SelectedModel::SemanticMeanEqual, "semantic_mean_equal"),
        ] {
            assert_eq!(model_fields(&model), (name, None));
        }
        assert_eq!(count(100_001), 100_001);
    }
}
