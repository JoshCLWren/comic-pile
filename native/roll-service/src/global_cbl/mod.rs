//! Global CBL definitions, adoption, and participation projection (#6288).
//!
//! One shared canonical definition exists per logical CBL (created by the
//! #6287/#6289 backfill in `global_cbl_definitions`). Every reader who adopts
//! it gets exactly one personal participation record: a `custom_cbl_lists`
//! row linked through `global_cbl_definition_adoptions`, whose entries are
//! the caller's own issues mapped from the definition's canonical comic
//! references. Adoption never marks issues read or unread, changes ratings,
//! resets a queue, or edits another reader's graph.
//!
//! ## Authored vs personal field classification (execution decision record)
//!
//! Shared fields are source defaults. Adoption seeds one personal mode,
//! membership, order and gate set from a frozen revision. Afterwards, edits to
//! the source never rewrite a reader's execution graph or progress. Only an
//! explicit personal edit or reviewed replacement can change that graph.

pub mod adoption;
pub mod api;
pub mod cutover;
pub mod discovery;
pub mod domain;
pub mod dto;
pub mod edit;
pub mod participation;
pub mod reconciliation;
pub mod reconciliation_helpers;
pub mod reconciliation_loader;
pub mod reconciliation_types;
pub mod source_adoption;
pub(crate) mod unresolved_evidence;
