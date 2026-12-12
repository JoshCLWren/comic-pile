//! Compact health classification shared by the graph diagnostic and Roll.

use crate::option_inputs::OptionInputs;
use serde::Serialize;

/// Compact health of one loaded Reading List snapshot.
///
/// The same classification backs the full graph diagnostic and the Roll
/// eligible-pool projection, so the two surfaces can never disagree about
/// whether the snapshot is healthy, contains a persisted cycle, or has an
/// unresolved reference no evaluator may run on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReadingGraphStatus {
    /// The canonical validator accepted the snapshot.
    Ok,
    /// A persisted cycle was isolated; unaffected series stay usable.
    Cycle,
    /// The snapshot has unresolved references; nothing may be evaluated.
    Invalid,
}

impl ReadingGraphStatus {
    /// Classify a snapshot exactly as the graph resource reports it.
    ///
    /// `invalid` wins because an unresolved reference makes every derived
    /// answer untrustworthy. A contained cycle is still a real problem even
    /// when the die has eligible candidates, so it is never hidden behind a
    /// non-empty pool. `validated` is `None` when the caller only holds raw
    /// inputs and cannot yet distinguish a cycle from a healthy graph.
    pub(crate) fn of(
        inputs: &OptionInputs,
        validated: Option<&crate::reading_constraints::ValidatedReadingInputs>,
    ) -> Self {
        if !inputs.unresolved.is_empty() {
            Self::Invalid
        } else if validated.is_some_and(|validated| validated.graph_problem().is_some()) {
            Self::Cycle
        } else {
            Self::Ok
        }
    }

    /// Stable wire spelling used by log fields and string status fields.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Cycle => "cycle",
            Self::Invalid => "invalid",
        }
    }
}
