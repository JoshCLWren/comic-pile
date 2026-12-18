//! Candidate families shared by chronological and grouped validation.
//!
//! Every family is scored on the same validation rows. The combined
//! family's candidate set is the historical one, so adding the paired
//! comparison cannot silently change which combined estimator wins.

use super::ridge_design::RidgeDesign;
use super::solve::fit_design;
use super::{AffinityConfig, FeatureFamily, Fit, Pooling, PreparedRow, SelectedModel};
use std::collections::BTreeMap;

pub(super) struct Candidate {
    pub(super) model: SelectedModel,
    pub(super) coefs: BTreeMap<String, f64>,
}

/// Frozen inputs call custom content custom; the live tag adapter uses tag.
pub(in crate::affinity) fn semantic_coefficients(namespaces: &[String]) -> BTreeMap<String, f64> {
    namespaces
        .iter()
        .filter(|ns| {
            matches!(
                ns.as_str(),
                "character" | "team" | "story_arc" | "custom" | "tag"
            )
        })
        .map(|ns| (ns.clone(), 1.0))
        .collect()
}

/// Candidates for one family on one pooling strategy. `fit` already
/// contains only the family's features, so "all namespaces" means all of
/// that family's namespaces.
pub(super) fn candidates(
    train: &[PreparedRow],
    fit: &Fit,
    family: FeatureFamily,
    cfg: &AffinityConfig,
) -> Vec<Candidate> {
    let mut out = Vec::new();
    if family == FeatureFamily::PersonalBaseline {
        out.push(Candidate {
            model: SelectedModel::PersonalMean,
            coefs: BTreeMap::new(),
        });
        return out;
    }
    let design = RidgeDesign::new(train, fit, &fit.namespaces);
    let all = fit_design(
        &design,
        &fit.namespaces,
        (0..fit.namespaces.len()).collect(),
        cfg,
    );
    if fit.pooling == Pooling::Mean {
        out.push(Candidate {
            model: SelectedModel::PersonalMean,
            coefs: BTreeMap::new(),
        });
        let semantic = semantic_coefficients(&fit.namespaces);
        if !semantic.is_empty() {
            out.push(Candidate {
                model: SelectedModel::SemanticMeanEqual,
                coefs: semantic,
            });
        }
        let creators: Vec<_> = fit
            .namespaces
            .iter()
            .enumerate()
            .filter_map(|(i, ns)| ns.starts_with("creator:").then_some(i))
            .collect();
        if !creators.is_empty() {
            out.push(Candidate {
                model: SelectedModel::CreatorMeanRidge,
                coefs: fit_design(&design, &fit.namespaces, creators, cfg),
            });
        }
        let model = match family {
            FeatureFamily::CreatorOnly => SelectedModel::ProviderMeanRidge,
            FeatureFamily::TagOnly => SelectedModel::TagMeanRidge,
            FeatureFamily::Combined => SelectedModel::CombinedMeanRidge,
            FeatureFamily::PersonalBaseline => unreachable!("handled above"),
        };
        out.push(Candidate { model, coefs: all });
    } else {
        let model = match family {
            FeatureFamily::CreatorOnly => SelectedModel::CreatorExtremaRidge,
            FeatureFamily::TagOnly => SelectedModel::TagExtremaRidge,
            FeatureFamily::Combined => SelectedModel::CombinedExtremaRidge,
            FeatureFamily::PersonalBaseline => unreachable!("handled above"),
        };
        out.push(Candidate { model, coefs: all });
    }
    out
}
