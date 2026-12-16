//! Candidate families shared by chronological and grouped validation.
use super::{fit_design, AffinityConfig, Fit, Pooling, PreparedRow, RidgeDesign, SelectedModel};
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

/// Approved v1 policy: the five compared estimators use identical folds.
pub(super) fn candidates(train: &[PreparedRow], fit: &Fit, cfg: &AffinityConfig) -> Vec<Candidate> {
    let mut out = Vec::new();
    let design = RidgeDesign::new(train, fit, &fit.namespaces);
    let combined = fit_design(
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
        out.push(Candidate {
            model: SelectedModel::CombinedMeanRidge,
            coefs: combined,
        });
    } else {
        out.push(Candidate {
            model: SelectedModel::CombinedExtremaRidge,
            coefs: combined,
        });
    }
    out
}
