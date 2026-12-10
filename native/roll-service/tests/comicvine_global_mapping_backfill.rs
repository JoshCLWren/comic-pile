#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6517: backfill global ComicVine mappings with user 1 precedence (DB-backed).
//!
//! Covers the owner decision of 2026-12-03 with two users and identical comics:
//! agreeing/conflicting confirmations in both insertion orders, nonconfirmed
//! evidence, no user 1 mapping, annual/volume ambiguity, conflicting user 1
//! evidence, an already-effective mapping, idempotent reruns, reconciliation
//! accounting for every user 1 confirmed ComicVine id, and byte-identical
//! personal reader rows.

#[path = "global_mapping_backfill/ambiguity.rs"]
mod ambiguity;
#[path = "global_mapping_backfill/fixtures.rs"]
mod fixtures;
#[path = "global_mapping_backfill/helpers.rs"]
mod helpers;
#[path = "global_mapping_backfill/idempotency.rs"]
mod idempotency;
#[path = "global_mapping_backfill/precedence.rs"]
mod precedence;
#[path = "global_mapping_backfill/snapshots.rs"]
mod snapshots;
