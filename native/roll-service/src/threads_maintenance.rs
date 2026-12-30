//! Queue collection SQL and server-side maintenance browse filters (#6204).
//!
//! The Queue rows, their display ranks, filtered totals, series cover and the
//! per-series unmapped/missing-cover maintenance summary all derive from one
//! statement built in [`sql`]. [`filter`] owns the issue-level predicate so the
//! row filter, filtered count and maintenance summary share one definition, and
//! [`rows`] owns the bounded per-series projection.

mod cover;
mod filter;
mod rows;
mod sql;

pub use cover::{cover_url_expression, TYPED_COVER_JOIN};
pub use filter::{parse_tag_filter_ids, tag_filter_clause, QueueBrowseFilter};
pub use rows::{ThreadMaintenanceIssue, ThreadMaintenanceSummary, MAINTENANCE_ISSUE_LIMIT};
pub use sql::build_threads_sql;
