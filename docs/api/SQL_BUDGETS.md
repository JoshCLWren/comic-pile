# Historical SQL-budget registry (retired November 15, 2026)

<!-- docs-path-check: historical -->

The owner canceled the mandatory per-route SQL-budget and
`pg_stat_statements` parity program. The old hand-maintained central list
`docs/api/sql-budget-sources.json` was deleted in #7430; nothing consumed it at
check time after #6752 removed the generated inventory that used to merge it.
Its provenance remains in git history. Per-operation evidence survives only in
the `sql_budget` blocks of `docs/api/route-fragments/*.json`, which the derived
catalogue carries through; no central list is maintained. **These values are
not active performance requirements, test coverage targets, or grounds for new
issues.**

Do not add budgets for newly migrated routes or require a numeric query ceiling
in CI or review. The standing engineering standard is in `AGENTS.md`:
prefer set-based, bounded PostgreSQL queries; avoid N+1 and repeated round
trips; preserve correct transactions and ownership; and investigate measured
performance regressions with targeted checks when they actually occur.

The original tracking issues #4737 and #4988 and their children #5146–#5151
were closed as not planned. Their dedicated unfinished PRs were closed unmerged.
