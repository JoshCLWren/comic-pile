//! Reconciliation report for shared CBL definitions and personal state (#6293).
//!
//! Compares the migrated/rollout baseline with live definition and the caller's
//! live personal state. Personal-state deltas are computed only for the
//! authenticated caller and never expose another reader's state.

pub use crate::global_cbl::reconciliation_loader::load_reconciliation_report;
pub use crate::global_cbl::reconciliation_types::DefinitionReconciliationReport;
