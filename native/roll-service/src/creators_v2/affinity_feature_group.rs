//! HTTP DTO for namespace-neutral affinity feature groups (#7172).

use crate::affinity::FeatureGroup;
use serde::Serialize;
use utoipa::ToSchema;

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct FeatureGroupDto {
    pub namespace: String,
    pub display_label: String,
    pub sources: Vec<String>,
    pub known_features: i64,
    pub total_features: i64,
    pub coverage: f64,
}

impl From<&FeatureGroup> for FeatureGroupDto {
    fn from(value: &FeatureGroup) -> Self {
        Self {
            namespace: value.namespace.clone(),
            display_label: value.display_label.clone(),
            sources: value.sources.clone(),
            known_features: count(value.known_features),
            total_features: count(value.total_features),
            coverage: value.coverage,
        }
    }
}

fn count(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}
