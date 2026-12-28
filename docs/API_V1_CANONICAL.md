# Retained `/api/v1` API Surface

> **Status: archival record.** The `/api/v1` surface is retired. No `/api/v1`
> operations are mounted, published, or authorized for new consumers. Use
> [API.md](API.md) and the canonical OpenAPI snapshot
> (`frontend/src/generated/openapi.json`) for the contract to code against.
<!-- docs-path-check: historical -->

This document supported the `/api/v1` normalization audit (#642, #954) and the
Rust v2-only end state in #4335 / #4456. It now records that the retained v1
surface is empty.

## Current runtime

The Python application runtime is retired; there is no Python handler, process,
module, or deployed function behind any `/api/v1` path. The native Rust ingress
`api/native_api.rs` serves `/api/*` through the single Axum router
(`vercel.json` routes `/api(?:/.*)?` to it). No `/api/v1` operation is mounted.

There are 0 retained `/api/v1` operations.

## Retired slices

The former v1 operations were retired by their owning slices/migrations,
including:

- Reading-order groups collection/detail/order (`/api/v1/reading-order-groups...`) retired; canonical resource is `/api/v2/readingOrderGroups...`.
- Thread exclude/restore/reactivate v1 writers retired by #5934 in favor of v2 queue-exclusion and thread reactivation resources.
- Thread dependency/blocking-info/connected v1 reads retired by #5979 in favor of v2 thread eligibility/connection resources.
- Thread detail/completed/excluded/stale v1 reads retired by #5972 in favor of v2 thread reads.
- Thread action dispatcher and dependency-order-check retired by #6766; surviving behavior is on canonical v2 resources.
- CBL/issue-identity v1 reads retired by #6766 in favor of v2 CBL routes.

The derived catalogue (`scripts/route_inventory.mjs`, in memory, #6752) is
authoritative for the exact live route list, built from
`docs/api/route-fragments/` plus the residual
`docs/api/route-catalogue-baseline.json`.

## Retirement rule

Do not add new v1 endpoints. If a v1 path must exist temporarily, name the
owner, the v2 replacement, and the removal issue before merging.
