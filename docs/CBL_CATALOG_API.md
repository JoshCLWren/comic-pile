# Shared CBL catalog API

Authenticated readers browse the persisted source catalog, including readers with no comics. These native read-only routes do not reconcile owned issues, create Reading Lists, or fetch GitHub.

- `GET /api/v2/cblSources?filter=folder:DC` returns immediate child folders, breadcrumbs, and a page of directly contained source lists. Omit the filter (or use `folder:`) for the root.
- `filter=q:<term>` (or a bare term) searches names and source-relative paths across the whole catalog. Search treats `%` and `_` literally; a nonempty query ignores folder scope. `filter=all` discovers sources across every folder.

The single AIP-122 List collection serves both browse and discovery. `order_by` is `name` (default) or `path`, `page_size` is bounded at 100, and a one-based page position is carried in the opaque `page_token` (never a non-canonical `page=` parameter). Tokens are bound to their filter, ordering and page size, so a replayed token from a different query is rejected with 400. `total`, `total_pages`, `has_next`, and `has_previous` describe the complete matching set while `catalog_total` is the whole active catalog. Ordering is stable by name, source path, then source-list ID. Pages beyond the matching set clamp to the last nonempty page. Empty root/search results are successful empty responses. Missing folders return 404, malformed paths 400, and invalid pagination 422. Pool-acquisition outages use the global 503 `database_unavailable` envelope.

Folder paths preserve spaces and forward slashes. Empty/traversal segments, backslashes, and control characters are rejected. Read-only source detail is `GET /api/v2/cblSources/{source_id}` and exact Comic Vine occurrences are `GET /api/v2/cblOccurrences?filter=<comicvine-issue-id>`; both keep bounded entry/occurrence pagination and public catalog provenance. The v1 discover/browse/detail/by-comicvine-issue paths remain as retired native aliases until production proof, and no new caller uses them.

The native implementation is `native/roll-service/src/cbl_sources_v2.rs` with shared folder helpers in `native/roll-service/src/cbl_catalog.rs`. Indexes and `pg_trgm` are owned by the refinery baseline (`native/migrate/migrations/V1__baseline.sql`), not an active Alembic revision. The catalog is read-only; source ingestion is a separate operational concern.

Focused verification uses the native DB-backed HTTP suite:

```bash
RUST_ROLL_TEST_DATABASE_URL=postgresql://... \
  cargo test --locked -p comicpile-roll-service --test cbl_catalog
```

Coverage includes nested folders, pagination/clamping, literal wildcard characters, inactive sources, and error contracts. Dedicated route-precedence and ownership assertions are not claimed here; preserve those checks in the owning HTTP/auth suites when they change.
