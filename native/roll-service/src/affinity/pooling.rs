//! A single weighting rule for fitting, validation and signed explanations.
use super::engine::Fit;
use super::FeatureKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pooling {
    Mean,
    TopPositive,
    TopNegative,
    SignedExtrema,
    EvidenceWeighted,
}

impl Pooling {
    #[cfg(test)]
    pub(super) const ALL: [Self; 5] = [
        Self::Mean,
        Self::TopPositive,
        Self::TopNegative,
        Self::SignedExtrema,
        Self::EvidenceWeighted,
    ];

    /// Top-k uses at most two entities of the requested sign. Signed extrema
    /// averages the strongest of each available sign, never padding with zero.
    /// Input keys are unique and in canonical order, so ties are reproducible.
    pub(super) fn pool<'a>(
        self,
        keys: impl Iterator<Item = &'a FeatureKey>,
        fit: &Fit,
        mut record: impl FnMut(&'a FeatureKey, f64),
    ) -> Option<f64> {
        let mut known: Vec<_> = keys
            .filter_map(|key| fit.effects.get(key).map(|&(effect, n)| (key, effect, n)))
            .collect();
        match self {
            Self::Mean | Self::EvidenceWeighted => {}
            Self::TopPositive | Self::TopNegative => {
                let positive = self == Self::TopPositive;
                known.retain(|(_, v, _)| if positive { *v > 0.0 } else { *v < 0.0 });
                known.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
                known.truncate(2);
            }
            Self::SignedExtrema => {
                let low = known
                    .iter()
                    .filter(|x| x.1 < 0.0)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .copied();
                let high = known
                    .iter()
                    .filter(|x| x.1 > 0.0)
                    .min_by(|a, b| b.1.total_cmp(&a.1))
                    .copied();
                known.clear();
                known.extend(low);
                known.extend(high);
            }
        }
        if known.is_empty() {
            return None;
        }
        let weight = |n: usize| {
            if self == Self::EvidenceWeighted {
                n as f64
            } else {
                1.0
            }
        };
        let denominator: f64 = known.iter().map(|x| weight(x.2)).sum();
        let mut total = 0.0;
        for (key, effect, n) in known {
            let part = effect * weight(n) / denominator;
            record(key, part);
            total += part;
        }
        Some(total)
    }
}
