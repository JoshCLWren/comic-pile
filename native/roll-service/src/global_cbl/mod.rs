//! Shared global CBL definition discovery, adoption and participation projection.
//!
//! #6288: readers discover and adopt shared CBL definitions (source-backed or
//! custom), each receiving an independent participation record mapped to their
//! own issues while a single canonical definition remains. Adoption never marks
//! issues read or unread, changes ratings, resets a queue, or edits another
//! reader's graph. Definition edits require trusted authorship and an expected
//! revision (optimistic concurrency: 403 for non-authors, 409 for stale
//! revisions).
//!
//! Domain rules and transactions live here; SQL stays behind the shared helpers
//! in `crate::db`. Handlers are thin and delegate to `domain` and
//! `participation`.

pub mod api;
pub mod domain;
pub mod participation;
