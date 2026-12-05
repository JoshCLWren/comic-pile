//! Retired: the standalone Identity Inbox is gone.
//!
//! Exact-issue mapping review now lives in Queue and the shared comic mapping
//! controls. This module keeps only its declaration so a concurrent `main`
//! edit to the adjacent module list cannot turn the retirement into a merge
//! conflict; it contains no handlers, routes, DTOs or SQL.
