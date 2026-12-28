## Summary

Issue #7795 cannot be implemented because its dependency #8018 (shared sourced comic facts model) is not merged into main.

## Blocking Issue

- #8018: docs: design shared sourced comic facts - PR #8184 / commit a9f24e18f5 is not merged into main

## Impact

Without #8018, the core tables (entities, entity_source_ids, facts, fact_sources) do not exist. Issue #7795 explicitly requires reading creators/characters/teams/arcs from #8018's shared facts, never from comicvine_* tables directly or tags. The acceptance test for #7795 requires facts from two sources, one of which is not ComicVine - impossible without #8018's multi-source model.

## Scope

The scope of #7795 (DB migration, admin API, shared query helper, roll filters, library search, comic page, predicted rating, frontend) exceeds one job and requires #8018 to be implemented first.

## Evidence

- Git commit 18f31858d: 'stuck nemotron-1: Issue #7795 cannot be implemented yet...'
- Docs/COMIC_FACTS_DESIGN.md contains the design for #8018 but is not merged
- Tree is clean on main; no changes made to implement #7795 without #8018
