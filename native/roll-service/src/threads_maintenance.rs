//! Queue collection SQL and server-side maintenance browse filters (#6204).
//!
//! The Queue rows, their display ranks, filtered totals, series cover and the
//! per-series unmapped/missing-cover maintenance summary all derive from one
//! statement built in [`sql`]. [`filter`] owns the issue-level predicate so the
//! row filter, filtered count and maintenance summary share one definition,
//! [`tag_filter`] owns the effective-tag selection predicate (#8277), and
//! [`rows`] owns the bounded per-series projection.

mod cover;
mod filter;
mod rows;
mod sql;
mod tag_filter;

pub use filter::QueueBrowseFilter;
pub use tag_filter::{parse_tag_filter, tag_filter_predicate, MAX_TAG_FILTER_VALUES};
pub use rows::{ThreadMaintenanceIssue, ThreadMaintenanceSummary, MAINTENANCE_ISSUE_LIMIT};
pub use cover::{cover_url_expression, TYPED_COVER_JOIN};
pub use sql::{build_threads_sql, SetBinds};
