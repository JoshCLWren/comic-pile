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
//! Authored fields live on the shared definition and propagate to every
//! adopter's participation on a trusted edit:
//! `name`, `description`, `mode`, entry `position`,
//! `external_issue_identity_id` / `issue_id` comic references,
//! `is_checkpoint`, `checkpoint_target_issue_ids`, `gate`, and source links.
//!
//! Personal fields live on the reader's participation and are never copied
//! into the shared definition nor overwritten by propagation: entry
//! `skipped`, overlap decisions, read state, ratings, queue position,
//! exclusions, and personal progress. A definition edit rewrites only the
//! authored projection of each participation list and preserves those
//! personal fields by issue identity.

pub mod adoption;
pub mod api;
pub mod api_docs;
pub mod discovery;
pub mod domain;
pub mod edit;
pub mod participation;
pub mod reconciliation;
pub mod reconciliation_helpers;
pub mod reconciliation_loader;
pub mod reconciliation_types;
pub mod source_adoption;
