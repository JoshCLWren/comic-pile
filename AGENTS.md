# AGENTS.md

Guidelines for AI agents. Mechanical rules live in executable checks; run them
instead of reading about them. Keep this file to dispatch rules and judgment
calls that no check can make.

## Operating rules

- **High ownership.** If you find a bug, fix it. Never label a failure
  "pre-existing" and move on. Add a regression test.
- **Never skip, disable, or weaken tests.** Fix the test or the code. Never
  bypass hooks (`--no-verify`) or suppress lints.
- **PR feedback is done only when pushed.** Edit → verify → commit → push.
- **Do not create GitHub issues, sub-issues, or split work into new tickets**
  without an explicit interactive owner instruction. Record out-of-scope
  discoveries in the existing issue/PR handoff. A failing `main` check is not a
  new issue.
- **Do not use CI as a local debugger.** Reproduce and fix locally first.
- Open PRs ready for review; draft only when the user asks.

## Read before you start

| Work | Read |
| --- | --- |
| Any issue or PR | `docs/ISSUE_EXECUTION_PROTOCOL.md` |
| Factory / autonomous delivery | [docs/AUTONOMOUS_FACTORY_POLICY.md](docs/AUTONOMOUS_FACTORY_POLICY.md), [docs/OBJECTIVE_FIRST_ENGINEERING_CONTRACT.md](docs/OBJECTIVE_FIRST_ENGINEERING_CONTRACT.md), `docs/CHATGPT_FACTORY_PROMPT.md`, `docs/FACTORY_GITHUB_VISIBILITY.md` |
| Frontend visual change | `docs/FRONTEND_VISUAL_GRAMMAR.md` (mandatory) |
| Rust review rules | `.greptile/config.json` |
| Local factory session | Load the `local-factory-session` skill before the first commit, then `local-factory-next-task` / `github-issue-kanban` |

Factory code, tests and skills live in Rotisserie. This repository keeps only
`.rotisserie/config.toml`, installed workflows and `.github/` state; never add
factory scripts here. Local sessions get them from Rotisserie's overlay.

## Verify before push

`python3 scripts/agent_check.py` selects and runs the gates for the files you
changed. Add `--dry-run` to see the commands, `--staged` for the index.

- Python: `ruff check .` and `ty check --error-on-warning` with **no path
  arguments**, then `bash scripts/lint.sh`.
- Rust: `cargo fmt --all`, then `bash scripts/check-rust-factory-prepush.sh`.
- Frontend: `pnpm --dir frontend run lint`, `typecheck`, then `build`.
- Tests: run only the files or cases covering the change. Do not run bare
  `pytest`, `pnpm test`, `cargo test --workspace`, or coverage locally.
- Re-run after every later edit; a green run is stale as soon as sources change.

Whole-repo Ruff/ty are required even though `scripts/lint.sh` does not run them.

## Code contracts

These are enforced by the listed check; read the failure message instead of
duplicating the rule here.

| Contract | Check |
| --- | --- |
| Source files ≤ 500 lines (ratchet; caps are bot-owned) | `python3 scripts/check_file_size.py` |
| Every native route module has a DB-backed HTTP test | `node scripts/check_native_route_db_tests.mjs` |
| Route PRs edit only `docs/api/route-fragments/*.json` | `python3 scripts/check_route_fragment_guard.py` |
| One canonical OpenAPI snapshot is committed; generated TS/client never are | `pnpm run generate:api-contract`, `node scripts/check_openapi_snapshot.mjs` |
| Docs links, anchors, stale runtime claims, root sprawl | `python3 scripts/check_markdown_docs.py`, `node scripts/check_doc_code_paths.mjs` |
| No ad-hoc overlays; dialogs/menus use approved primitives | `frontend/src/unit/OverlayConformance.test.tsx` |
| Frozen changelog is not edited | `python3 scripts/check_agent_context.py --base origin/main` |
| Agent-instruction size and duplication | `python3 scripts/check_agent_context.py` |

Route outputs (`vercel.json`, `docs/api/v2-route-inventory.json`,
`docs/api/route-fragments/vercel-rewrites.json`, and the generated block below)
are bot-owned and regenerated post-merge. Do not hand-edit them.
On OpenAPI snapshot conflict, never hand-merge JSON: regenerate from the merged Rust source with `pnpm run generate:api-contract` in the same PR.

`docs/changelog.md` and `docs/changelog.d/` are frozen provenance; release notes publish after merge from the release ledger, and a publication delay never blocks an implementation PR.

## API version is not implementation language

`v1` / `v2` in a path is a contract version, not a runtime. Before changing an
operation, trace its exact method and path, current ingress, generated contract,
real callers, and SQL/transaction behavior. A Rust cutover keeps the same URL and
wire contract. Never redirect `/api/v1/...` to `/api/v2/...` as a shortcut.
Verify same-path behavior with focused tests and, for a deployed change, a real
authenticated production request.

## Backend judgment rules

Native Rust only: axum plus `tokio-postgres` / `deadpool-postgres` in
`native/roll-service`. Do not recreate `app/`, `comic_pile/` or `alembic/`.

- Handlers validate, authorize and delegate; domain modules own rules and
  transactions; SQL stays behind shared helpers in `native/roll-service/src/db.rs`.
- Read PostgreSQL `int4` as `i32` (or `::bigint` in SQL); never `row.get::<i64>`
  on an `int4` column.
- Bound request-supplied counts and ranges; use checked arithmetic before
  allocating, looping or inserting.
- Take the per-reader queue advisory lock before thread/issue row locks.
- No SQL in loops over rows. Prefer set-based joins/CTEs and `= ANY($1)`.
- Ownership failures return `404`, not another account's resource existence.
- New or changed writers need a concurrent DB test against sibling writers.
- Durable reading history is `ReadingSession`, never `Session`; see
  [docs/READING_SESSION_NAMING.md](docs/READING_SESSION_NAMING.md).

Do not require numeric per-route SQL budgets or `pg_stat_statements` proof; that
program is canceled. Profile a demonstrated slow query and add a focused test.

## Frontend judgment rules

- Server state uses TanStack Query. `frontend/src/query/` is the canonical source
  of truth for keys, the shared client and cache effects; follow those files
  rather than inventing local fetch hooks.
- Any layout, styling, dialog, sticky-chrome, icon or theme change must satisfy
  `docs/FRONTEND_VISUAL_GRAMMAR.md`.
- Adding an `App.tsx` route requires classification in `src/seo/routeSeo.ts`,
  `public/robots.txt`, and the SEO tests.

## Commands

```bash
make dev                 # native API :8010 + Vite :5173
make migrate             # Rust refinery runner
make docker-test-up      # PostgreSQL test topology (:5437; app :8000)
cargo test -p comicpile-roll-service <filter>
cd frontend && pnpm exec vitest run <file>
cd frontend && pnpm exec playwright test <spec> --project=chromium
```

Build the frontend before Playwright (`pnpm --dir frontend run build`). Chromium
is the required target; Firefox/WebKit are optional diagnostics. The regression
lane is governed by the `e2e-chromium-regression` skill and
`docs/e2e-behavior-inventory.yaml`.

DB-backed Rust HTTP tests need `RUST_ROLL_TEST_DATABASE_URL`; never point it at
production or a shared database. Migrations are append-only files under
`native/migrate/migrations/`.

## Git and factory

Branch from `main`; imperative, component-scoped commit messages. Apply the
factory label state machine in `docs/AUTONOMOUS_FACTORY_POLICY.md` automatically
and leave exactly one next-action owner label. Never wait for the user to request
routine label corrections.

## Deployed route summary

<!-- route-burndown:begin (generated by scripts/generate_route_burndown.mjs, issue #4739) -->
> Generated by `scripts/generate_route_burndown.mjs` (issue #4739); rerun it after changing `vercel.json`, route fragments, or the inventory. Do not hand-edit. API version is not implementation language.
- Live v2 operations: 211 (211 native-rust + 0 python-fastapi); ingress: `/api/native_api.rs` (via `vercel.json`). Full-surface inventory (v2, v1, unversioned, catch-all) and per-operation callers: see `docs/api/v2-route-inventory.json` `full_surface` (authoritative).
- Python surface: 8 ops (v1 8 + unversioned 0); v1: 0 live / 0 migrated (shadowed); unversioned: 0 live / 0 migrated (shadowed); remaining methods use explicit Python exceptions. Catch-all: `/api(?:/.*)? -> /api/native_api.rs` (Rust JSON 404).

Deployed runtime by cutover owner (`METHOD path -> runtime`):
- #4335 (44, native-rust): `GET /api/v2/identity-inbox`; `GET /api/v2/identity-inbox/issue-matches`; `GET /api/v2/identity-inbox/{mapping_id}`; `POST /api/v2/identity-inbox/{mapping_id}/confirmations`; `POST /api/v2/identity-inbox/{mapping_id}/deferrals`; `POST /api/v2/identity-inbox/{mapping_id}/rejections`; `POST /api/v2/identity-inbox/{mapping_id}/skips`; `POST /api/v2/issue-read-marker-removals`; `POST /api/v2/issue-read-markers`; `GET /api/v2/issues/{issue_id}`; `GET /api/v2/issues/{issue_id}/dependencies`; `PUT /api/v2/issues/{issue_id}/position`; `DELETE /api/v2/issues/{issue_id}/read-markers`; `POST /api/v2/issues/{issue_id}/read-markers`; `GET /api/v2/issues/{issue_id}/reader-context`; `GET /api/v2/queue-entries/{thread_id}`; `PATCH /api/v2/queue-entries/{thread_id}`; `POST /api/v2/queue-orders`; `POST /api/v2/reading-boundaries`; `GET /api/v2/reading-mode`; `PUT /api/v2/reading-mode`; `POST /api/v2/reading-mode/suggestion-dismissals`; `POST /api/v2/reading-mode/suggestions`; `POST /api/v2/reading-sessions`; `GET /api/v2/roll/bootstrap`; `POST /api/v2/roll/dice-command`; `POST /api/v2/roll/offer`; `POST /api/v2/roll/reset`; `GET /api/v2/tags`; `POST /api/v2/tags`; `GET /api/v2/tags/effective/issues/{issue_id}`; `GET /api/v2/tags/effective/plans/{plan_id}`; `GET /api/v2/tags/effective/threads/{thread_id}`; `GET /api/v2/tags/effective/threads/{thread_id}/issues`; `DELETE /api/v2/tags/{tag_id}`; `GET /api/v2/tags/{tag_id}`; `PATCH /api/v2/tags/{tag_id}`; `POST /api/v2/tags/{tag_id}/assignment-batches`; `POST /api/v2/tags/{tag_id}/assignments`; `DELETE /api/v2/tags/{tag_id}/assignments/{target_type}/{target_id}`; `POST /api/v2/tags/{tag_id}/unassignment-batches`; `GET /api/v2/tags/{tag_id}/usage`; `GET /api/v2/users/me/preferences`; `PATCH /api/v2/users/me/preferences`
- #4342 (1, native-rust): `GET /api/v2/threads`
- #4443 (2, native-rust): `POST /api/v2/issues/cards`; `PATCH /api/v2/issues/{issue_id}`
- #4459 (8, native-rust): `GET /api/v2/auth/csrf`; `POST /api/v2/auth/forgot-password`; `POST /api/v2/auth/login`; `POST /api/v2/auth/logout`; `GET /api/v2/auth/me`; `POST /api/v2/auth/refresh`; `POST /api/v2/auth/register`; `POST /api/v2/auth/reset-password`
- #4595 (2, native-rust): `GET /api/v2/roll/die-state`; `GET /api/v2/roll/eligible-issue-ids`
- #4623 (1, native-rust): `GET /api/v2/issues/{issue_id}/comicvine`
- #4653 (4, native-rust): `POST /api/v2/issue-duplicate-reconciliation/apply`; `GET /api/v2/issue-duplicate-reconciliation/detect`; `POST /api/v2/issue-duplicate-reconciliation/preview`; `POST /api/v2/issue-duplicate-reconciliation/undo`
- #4684 (16, native-rust): `GET /api/v2/continuity-plans/{plan_id}/reader`; `GET /api/v2/continuity-plans/{plan_id}/recovery`; `POST /api/v2/continuity-plans/{plan_id}/recovery`; `POST /api/v2/dependencies/`; `DELETE /api/v2/dependencies/{dependency_id}`; `DELETE /api/v2/issues/{issue_id}`; `GET /api/v2/reading-graph`; `POST /api/v2/reading-graph/repairs`; `GET /api/v2/reading-lists`; `POST /api/v2/reading-lists`; `DELETE /api/v2/reading-lists/{list_id}`; `GET /api/v2/reading-lists/{list_id}`; `PUT /api/v2/reading-lists/{list_id}`; `GET /api/v2/reading-lists/{list_id}/reader`; `PUT /api/v2/threads/{thread_id}/issue-order`; `POST /api/v2/threads/{thread_id}/issues`
- #4822 (1, native-rust): `GET /api/v2/activity`
- #4835 (14, native-rust): `DELETE /api/v2/comicvine/issues/{issue_id}/identity`; `GET /api/v2/comicvine/issues/{issue_id}/identity`; `POST /api/v2/comicvine/issues/{issue_id}/identity:confirm`; `POST /api/v2/comicvine/issues/{issue_id}/identity:replace`; `POST /api/v2/comicvine/issues/{issue_id}/metadata:correct`; `GET /api/v2/comicvine/issues/{issue_id}/metadata:corrections`; `POST /api/v2/comicvine/issues/{issue_id}/metadata:refresh`; `POST /api/v2/comicvine/issues/{issue_id}/metadata:revert`; `POST /api/v2/comicvine/issues:import`; `GET /api/v2/comicvine/resolve`; `GET /api/v2/comicvine/search/series`; `GET /api/v2/comicvine/series/{comicvine_volume_id}/import-status`; `GET /api/v2/comicvine/series/{comicvine_volume_id}/issues`; `POST /api/v2/comicvine/series:import`
- #4836 (11, native-rust): `GET /api/v2/creators`; `GET /api/v2/creators/compare`; `GET /api/v2/creators/discoveries`; `GET /api/v2/creators/summaries`; `GET /api/v2/creators/team-chemistry`; `GET /api/v2/creators/{creator_key}`; `GET /api/v2/creators/{creator_key}/metrics/rating-distribution/{rating_value}`; `GET /api/v2/creators/{creator_key}/metrics/role-stats/{role}`; `GET /api/v2/creators/{creator_key}/metrics/series-stats/{series_key}`; `GET /api/v2/creators/{creator_key}/metrics/{metric_type}`; `GET /api/v2/creators/{creator_key}/series/{series_key}/issues`
- #4838 (18, native-rust): `GET /api/v2/continuity-plans/`; `POST /api/v2/continuity-plans/`; `POST /api/v2/continuity-plans/from-reading-order`; `POST /api/v2/continuity-plans/release-sources/`; `DELETE /api/v2/continuity-plans/release-sources/{source_id}`; `PATCH /api/v2/continuity-plans/release-sources/{source_id}`; `DELETE /api/v2/continuity-plans/{plan_id}`; `GET /api/v2/continuity-plans/{plan_id}`; `PUT /api/v2/continuity-plans/{plan_id}`; `DELETE /api/v2/continuity-plans/{plan_id}/dependencies/{dependency_id}`; `POST /api/v2/continuity-plans/{plan_id}/dependencies/{dependency_id}`; `GET /api/v2/continuity-plans/{plan_id}/membership`; `POST /api/v2/continuity-plans/{plan_id}/reading-orders/project`; `GET /api/v2/continuity-plans/{plan_id}/release-sources/`; `GET /api/v2/continuity-plans/{plan_id}/release-sources/reader`; `GET /api/v2/dependencies/blocked`; `GET /api/v2/dependencies/{dependency_id}`; `PATCH /api/v2/dependencies/{dependency_id}`
- #4839 (4, native-rust): `GET /api/v2/reading-sessions/{session_id}/details`; `GET /api/v2/reading-sessions/{session_id}/snapshots`; `GET /api/v2/undo/{session_id}/snapshots`; `POST /api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore`
- #4841 (6, native-rust): `POST /api/v2/reading-order-groups/{group_id}/issue-ranges`; `POST /api/v2/reading-order-groups/{group_id}/members`; `DELETE /api/v2/reading-order-groups/{group_id}/members/{member_id}`; `GET /api/v2/reading-order-groups/{group_id}/reading-plans`; `POST /api/v2/reading-order-groups:resolveMemberships`; `GET /api/v2/threads/{thread_id}/reading-order-group-memberships`
- #4844 (9, native-rust): `GET /api/v2/reading-lists/issue-candidates`; `POST /api/v2/reading-lists/{list_id}/adoption-commits`; `GET /api/v2/reading-lists/{list_id}/export`; `GET /api/v2/reading-lists/{list_id}/overlap-decisions`; `PUT /api/v2/reading-lists/{list_id}/overlap-decisions`; `DELETE /api/v2/reading-lists/{list_id}/overlap-decisions/{decision_id}`; `POST /api/v2/reading-lists/{list_id}/reading-plans/{plan_id}/adoption-commits`; `POST /api/v2/reading-lists/{list_id}/reading-plans/{plan_id}/applications`; `POST /api/v2/series-mapping-commits`
- #4849 (1, native-rust): `GET /api/v2/releases`
- #4850 (3, native-rust): `POST /api/v2/roll/dismiss-pending`; `POST /api/v2/roll/switch-prerequisite`; `POST /api/v2/roll/unsnooze`
- #4851 (4, native-rust): `GET /api/v2/reading-orders/`; `POST /api/v2/reading-orders/{reading_order_id}/items`; `POST /api/v2/reading-plan-sync/runs`; `GET /api/v2/reading-plan-sync/status`
- #4855 (1, native-rust): `GET /api/v2/demo-roll`
- #5435 (5, native-rust): `POST /api/v2/queue-exclusion-groups/{group_id}/restore`; `POST /api/v2/queue-exclusions`; `POST /api/v2/queue-exclusions/restore`; `POST /api/v2/queue-exclusions/status:check`; `POST /api/v2/reading-lists/memberships:check`
- #5694 (1, native-rust): `GET /api/v2/readerStats`
- #5702 (1, native-rust): `POST /api/v2/threads`
- #5703 (2, native-rust): `DELETE /api/v2/threads/{thread_id}`; `PATCH /api/v2/threads/{thread_id}`
- #5705 (1, native-rust): `POST /api/v2/threads:checkDuplicates`
- #5706 (2, native-rust): `GET /api/v2/threads/{thread_id}/creatorCredits`; `GET /api/v2/threads/{thread_id}/issues`
- #5708 (5, native-rust): `GET /api/v2/readingSessions`; `POST /api/v2/readingSessions`; `GET /api/v2/readingSessions/{session_id}`; `GET /api/v2/readingSessions/{session_id}/details`; `GET /api/v2/readingSessions/{session_id}/snapshots`
- #5710 (5, native-rust): `GET /api/v2/readingOrderGroups`; `POST /api/v2/readingOrderGroups`; `DELETE /api/v2/readingOrderGroups/{group_id}`; `GET /api/v2/readingOrderGroups/{group_id}`; `PATCH /api/v2/readingOrderGroups/{group_id}`
- #5712 (3, native-rust): `GET /api/v2/cblOccurrences`; `GET /api/v2/cblSources`; `GET /api/v2/cblSources/{source_id}`
- #5715 (2, native-rust): `POST /api/v2/continuityPlans/{plan_id}:previewReadingOrderProjection`; `GET /api/v2/threads/{thread_id}/readingOrders`
- #5716 (1, native-rust): `POST /api/v2/seriesMappings:preview`
- #5717 (3, native-rust): `GET /api/v2/users/me/tasteDiscoveries`; `POST /api/v2/users/me/tasteDiscoveries/{id}:dismiss`; `PATCH /api/v2/users/me/tasteSignals/{signal_id}`
- #5718 (1, native-rust): `POST /api/v2/bugReports`
- #5932 (1, native-rust): `POST /api/v2/threads/{thread_id}:reactivate`
- #5958 (1, native-rust): `GET /api/v2/cron/release-sync`
- #5959 (2, native-rust): `GET /api/v2/library/facets`; `GET /api/v2/library/issueMatches`
- #5960 (2, native-rust): `GET /api/v2/storyArcGroups`; `POST /api/v2/storyArcGroups:createReadingList`
- #5970 (1, native-rust): `GET /api/v2/threads/{thread_id}`
- #5976 (2, native-rust): `GET /api/v2/threads/{thread_id}/eligibility`; `POST /api/v2/threads:explainEligibility`
- #5977 (1, native-rust): `GET /api/v2/threads/{thread_id}/connections`
- #5978 (2, native-rust): `GET /api/v2/threads/{thread_id}/dependencies`; `GET /api/v2/threads/{thread_id}/issueDependencies`
- #6104 (1, native-rust): `GET /api/v2/images/proxy`
- #6288 (5, native-rust): `GET /api/v2/globalCblDefinitions`; `GET /api/v2/globalCblDefinitions/{definition_id}`; `PATCH /api/v2/globalCblDefinitions/{definition_id}`; `POST /api/v2/globalCblDefinitions/{definition_id}/adoptions`; `DELETE /api/v2/globalCblDefinitions/{definition_id}/adoptions/{adoption_id}`
- #6290 (1, native-rust): `POST /api/v2/globalCblDefinitions/{definition_id}/adoptions/{adoption_id}/readingPlans/{plan_id}/applications`
- #6293 (1, native-rust): `GET /api/v2/globalCblDefinitions/{definition_id}/reconciliation`
- #6499 (1, native-rust): `POST /api/v2/cblSources:compare`
- #6500 (1, native-rust): `GET /api/v2/reading-lists/{list_id}/cblCandidates`
- #6503 (1, native-rust): `GET /api/v2/cblSources/{source_id}/adoptionPreview`
- #6504 (2, native-rust): `POST /api/v2/cblSources/{source_id}:planAdoption`; `POST /api/v2/cblSources/{source_id}:previewReadingGraph`
- #6510 (2, native-rust): `GET /api/v2/roll/tagFilters`; `PUT /api/v2/roll/tagFilters`
- #6513 (1, native-rust): `GET /api/v2/creators/showcase`
- #6684 (1, native-rust): `POST /api/v2/threads:batchGet`
<!-- route-burndown:end -->
