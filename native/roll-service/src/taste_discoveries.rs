//! Retired Roll taste surface (#6284).
//!
//! The inference engine that populated taste signals was deleted long before
//! this issue, so the read, dismiss and verdict operations could never surface
//! a discovery. They are removed rather than re-wired; this module survives
//! only as an empty OpenAPI shell until the branch is next synchronized with
//! `main`, when the declaration can be deleted cleanly.

pub mod v2;
