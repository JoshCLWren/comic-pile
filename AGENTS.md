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
| Generated API artifacts are never committed | `node scripts/generate_api_artifacts.mjs` (gitignored) |
| Docs links, anchors, stale runtime claims, root sprawl | `python3 scripts/check_markdown_docs.py`, `node scripts/check_doc_code_paths.mjs` |
| No ad-hoc overlays; dialogs/menus use approved primitives | `frontend/src/unit/OverlayConformance.test.tsx` |
| Frozen changelog is not edited | `python3 scripts/check_agent_context.py --base origin/main` |
| Agent-instruction size and duplication | `python3 scripts/check_agent_context.py` |

Route outputs (`vercel.json`, `docs/api/v2-route-inventory.json`,
`docs/api/route-fragments/vercel-rewrites.json`, and the generated block below)
are bot-owned and regenerated post-merge. Do not hand-edit them.

`docs/changelog.md` and `docs/changelog.d/` are frozen provenance. Release notes
publish after merge from the release ledger; a publication delay never blocks an
implementation PR.

## API version is not implementation language

`v1` / `v2` in a path is a contract version, not a runtime. Before changing an
operation, trace its exact method and path, current ingress, generated contract,
real callers, and SQL/transaction behavior. A Rust cutover keeps the same URL and
wire contract. Never redirect `/api/v1/...` to `/api/v2/...` as a shortcut.
Verify same-path behavior with focused tests and, for a deployed change, a real
authenticated production request.

## Factory policy

Read [docs/AUTONOMOUS_FACTORY_POLICY.md](docs/AUTONOMOUS_FACTORY_POLICY.md) and
[docs/OBJECTIVE_FIRST_ENGINEERING_CONTRACT.md](docs/OBJECTIVE_FIRST_ENGINEERING_CONTRACT.md)
before starting any factory work. The factory policy governs how to pick tasks,
apply labels, and deliver PRs autonomously.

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

## Current deployed v2 runtime (generated from `vercel.json`)

> Generated by `scripts/generate_route_burndown.mjs` (issue #4739).
> Do not hand-edit; run `node scripts/generate_route_burndown.mjs`
> after changing `vercel.json`, route fragments, or the inventory.
> API version is not implementation language.

- Live v2 operations: 190 (190 native-rust + 0 python-fastapi).
- Native ingress: `/api/native_api.rs` (via `vercel.json`).
- Python surface: 12 ops (v1 12 + unversioned 0); v1: 0 live / 0 migrated (shadowed); unversioned: 0 live / 0 migrated (shadowed); remaining methods use explicit Python exceptions.
- Catch-all: `/api(?:/.*)? -> /api/native_api.rs` (Rust JSON 404).
- Full-surface inventory (v2, v1, unversioned, catch-all) and per-operation callers: see `docs/api/v2-route-inventory.json` `full_surface` (authoritative).

Deployed runtime by cutover owner (`METHOD path -> runtime`):

- #4335 (44): `GET /api/v2/identity-inbox -> native-rust`; `GET /api/v2/identity-inbox/issue-matches -> native-rust`; `GET /api/v2/identity-inbox/{mapping_id} -> native-rust`; `POST /api/v2/identity-inbox/{mapping_id}/confirmations -> native-rust`; `POST /api/v2/identity-inbox/{mapping_id}/deferrals -> native-rust`; `POST /api/v2/identity-inbox/{mapping_id}/rejections -> native-rust`; `POST /api/v2/identity-inbox/{mapping_id}/skips -> native-rust`; `POST /api/v2/issue-read-marker-removals -> native-rust`; `POST /api/v2/issue-read-markers -> native-rust`; `GET /api/v2/issues/{issue_id} -> native-rust`; `GET /api/v2/issues/{issue_id}/dependencies -> native-rust`; `PUT /api/v2/issues/{issue_id}/position -> native-rust`; `DELETE /api/v2/issues/{issue_id}/read-markers -> native-rust`; `POST /api/v2/issues/{issue_id}/read-markers -> native-rust`; `GET /api/v2/issues/{issue_id}/reader-context -> native-rust`; `GET /api/v2/queue-entries/{thread_id} -> native-rust`; `PATCH /api/v2/queue-entries/{thread_id} -> native-rust`; `POST /api/v2/queue-orders -> native-rust`; `POST /api/v2/reading-boundaries -> native-rust`; `GET /api/v2/reading-mode -> native-rust`; `PUT /api/v2/reading-mode -> native-rust`; `POST /api/v2/reading-mode/suggestion-dismissals -> native-rust`; `POST /api/v2/reading-mode/suggestions -> native-rust`; `POST /api/v2/reading-sessions -> native-rust`; `GET /api/v2/roll/bootstrap -> native-rust`; `POST /api/v2/roll/dice-command -> native-rust`; `POST /api/v2/roll/offer -> native-rust`; `POST /api/v2/roll/reset -> native-rust`; `GET /api/v2/tags -> native-rust`; `POST /api/v2/tags -> native-rust`; `GET /api/v2/tags/effective/issues/{issue_id} -> native-rust`; `GET /api/v2/tags/effective/plans/{plan_id} -> native-rust`; `GET /api/v2/tags/effective/threads/{thread_id} -> native-rust`; `GET /api/v2/tags/effective/threads/{thread_id}/issues -> native-rust`; `DELETE /api/v2/tags/{tag_id} -> native-rust`; `GET /api/v2/tags/{tag_id} -> native-rust`; `PATCH /api/v2/tags/{tag_id} -> native-rust`; `POST /api/v2/tags/{tag_id}/assignment-batches -> native-rust`; `POST /api/v2/tags/{tag_id}/assignments -> native-rust`; `DELETE /api/v2/tags/{tag_id}/assignments/{target_type}/{target_id} -> native-rust`; `POST /api/v2/tags/{tag_id}/unassignment-batches -> native-rust`; `GET /api/v2/tags/{tag_id}/usage -> native-rust`; `GET /api/v2/users/me/preferences -> native-rust`; `PATCH /api/v2/users/me/preferences -> native-rust`
- #4342 (1): `GET /api/v2/threads -> native-rust`
- #4443 (2): `POST /api/v2/issues/cards -> native-rust`; `PATCH /api/v2/issues/{issue_id} -> native-rust`
- #4459 (8): `GET /api/v2/auth/csrf -> native-rust`; `POST /api/v2/auth/forgot-password -> native-rust`; `POST /api/v2/auth/login -> native-rust`; `POST /api/v2/auth/logout -> native-rust`; `GET /api/v2/auth/me -> native-rust`; `POST /api/v2/auth/refresh -> native-rust`; `POST /api/v2/auth/register -> native-rust`; `POST /api/v2/auth/reset-password -> native-rust`
- #4595 (2): `GET /api/v2/roll/die-state -> native-rust`; `GET /api/v2/roll/eligible-issue-ids -> native-rust`
- #4623 (1): `GET /api/v2/issues/{issue_id}/comicvine -> native-rust`
- #4653 (4): `POST /api/v2/issue-duplicate-reconciliation/apply -> native-rust`; `GET /api/v2/issue-duplicate-reconciliation/detect -> native-rust`; `POST /api/v2/issue-duplicate-reconciliation/preview -> native-rust`; `POST /api/v2/issue-duplicate-reconciliation/undo -> native-rust`
- #4684 (16): `GET /api/v2/continuity-plans/{plan_id}/reader -> native-rust`; `GET /api/v2/continuity-plans/{plan_id}/recovery -> native-rust`; `POST /api/v2/continuity-plans/{plan_id}/recovery -> native-rust`; `POST /api/v2/dependencies/ -> native-rust`; `DELETE /api/v2/dependencies/{dependency_id} -> native-rust`; `DELETE /api/v2/issues/{issue_id} -> native-rust`; `GET /api/v2/reading-graph -> native-rust`; `POST /api/v2/reading-graph/repairs -> native-rust`; `GET /api/v2/reading-lists -> native-rust`; `POST /api/v2/reading-lists -> native-rust`; `DELETE /api/v2/reading-lists/{list_id} -> native-rust`; `GET /api/v2/reading-lists/{list_id} -> native-rust`; `PUT /api/v2/reading-lists/{list_id} -> native-rust`; `GET /api/v2/reading-lists/{list_id}/reader -> native-rust`; `PUT /api/v2/threads/{thread_id}/issue-order -> native-rust`; `POST /api/v2/threads/{thread_id}/issues -> native-rust`
- #4822 (1): `GET /api/v2/activity -> native-rust`
- #4835 (14): `DELETE /api/v2/comicvine/issues/{issue_id}/identity -> native-rust`; `GET /api/v2/comicvine/issues/{issue_id}/identity -> native-rust`; `POST /api/v2/comicvine/issues/{issue_id}/identity:confirm -> native-rust`; `POST /api/v2/comicvine/issues/{issue_id}/identity:replace -> native-rust`; `POST /api/v2/comicvine/issues/{issue_id}/metadata:correct -> native-rust`; `GET /api/v2/comicvine/issues/{issue_id}/metadata:corrections -> native-rust`; `POST /api/v2/comicvine/issues/{issue_id}/metadata:refresh -> native-rust`; `POST /api/v2/comicvine/issues/{issue_id}/metadata:revert -> native-rust`; `POST /api/v2/comicvine/issues:import -> native-rust`; `GET /api/v2/comicvine/resolve -> native-rust`; `GET /api/v2/comicvine/search/series -> native-rust`; `GET /api/v2/comicvine/series/{comicvine_volume_id}/import-status -> native-rust`; `GET /api/v2/comicvine/series/{comicvine_volume_id}/issues -> native-rust`; `POST /api/v2/comicvine/series:import -> native-rust`
- #4836 (11): `GET /api/v2/creators -> native-rust`; `GET /api/v2/creators/compare -> native-rust`; `GET /api/v2/creators/discoveries -> native-rust`; `GET /api/v2/creators/summaries -> native-rust`; `GET /api/v2/creators/team-chemistry -> native-rust`; `GET /api/v2/creators/{creator_key} -> native-rust`; `GET /api/v2/creators/{creator_key}/metrics/rating-distribution/{rating_value} -> native-rust`; `GET /api/v2/creators/{creator_key}/metrics/role-stats/{role} -> native-rust`; `GET /api/v2/creators/{creator_key}/metrics/series-stats/{series_key} -> native-rust`; `GET /api/v2/creators/{creator_key}/metrics/{metric_type} -> native-rust`; `GET /api/v2/creators/{creator_key}/series/{series_key}/issues -> native-rust`
- #4838 (18): `GET /api/v2/continuity-plans/ -> native-rust`; `POST /api/v2/continuity-plans/ -> native-rust`; `POST /api/v2/continuity-plans/from-reading-order -> native-rust`; `POST /api/v2/continuity-plans/release-sources/ -> native-rust`; `DELETE /api/v2/continuity-plans/release-sources/{source_id} -> native-rust`; `PATCH /api/v2/continuity-plans/release-sources/{source_id} -> native-rust`; `DELETE /api/v2/continuity-plans/{plan_id} -> native-rust`; `GET /api/v2/continuity-plans/{plan_id} -> native-rust`; `PUT /api/v2/continuity-plans/{plan_id} -> native-rust`; `DELETE /api/v2/continuity-plans/{plan_id}/dependencies/{dependency_id} -> native-rust`; `POST /api/v2/continuity-plans/{plan_id}/dependencies/{dependency_id} -> native-rust`; `GET /api/v2/continuity-plans/{plan_id}/membership -> native-rust`; `POST /api/v2/continuity-plans/{plan_id}/reading-orders/project -> native-rust`; `GET /api/v2/continuity-plans/{plan_id}/release-sources/ -> native-rust`; `GET /api/v2/continuity-plans/{plan_id}/release-sources/reader -> native-rust`; `GET /api/v2/dependencies/blocked -> native-rust`; `GET /api/v2/dependencies/{dependency_id} -> native-rust`; `PATCH /api/v2/dependencies/{dependency_id} -> native-rust`
- #4839 (4): `GET /api/v2/reading-sessions/{session_id}/details -> native-rust`; `GET /api/v2/reading-sessions/{session_id}/snapshots -> native-rust`; `GET /api/v2/undo/{session_id}/snapshots -> native-rust`; `POST /api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore -> native-rust`
- #4841 (6): `POST /api/v2/reading-order-groups/{group_id}/issue-ranges -> native-rust`; `POST /api/v2/reading-order-groups/{group_id}/members -> native-rust`; `DELETE /api/v2/reading-order-groups/{group_id}/members/{member_id} -> native-rust`; `GET /api/v2/reading-order-groups/{group_id}/reading-plans -> native-rust`; `POST /api/v2/reading-order-groups:resolveMemberships -> native-rust`; `GET /api/v2/threads/{thread_id}/reading-order-group-memberships -> native-rust`
- #4844 (9): `GET /api/v2/reading-lists/issue-candidates -> native-rust`; `POST /api/v2/reading-lists/{list_id}/adoption-commits -> native-rust`; `GET /api/v2/reading-lists/{list_id}/export -> native-rust`; `GET /api/v2/reading-lists/{list_id}/overlap-decisions -> native-rust`; `PUT /api/v2/reading-lists/{list_id}/overlap-decisions -> native-rust`; `DELETE /api/v2/reading-lists/{list_id}/overlap-decisions/{decision_id} -> native-rust`; `POST /api/v2/reading-lists/{list_id}/reading-plans/{plan_id}/adoption-commits -> native-rust`; `POST /api/v2/reading-lists/{list_id}/reading-plans/{plan_id}/applications -> native-rust`; `POST /api/v2/series-mapping-commits -> native-rust`
- #4849 (1): `GET /api/v2/releases -> native-rust`
- #4850 (3): `POST /api/v2/roll/dismiss-pending -> native-rust`; `POST /api/v2/roll/switch-prerequisite -> native-rust`; `POST /api/v2/roll/unsnooze -> native-rust`
- #4851 (4): `GET /api/v2/reading-orders/ -> native-rust`; `POST /api/v2/reading-orders/{reading_order_id}/items -> native-rust`; `POST /api/v2/reading-plan-sync/runs -> native-rust`; `GET /api/v2/reading-plan-sync/status -> native-rust`
- #4855 (1): `GET /api/v2/demo-roll -> native-rust`
- #5435 (5): `POST /api/v2/queue-exclusion-groups/{group_id}/restore -> native-rust`; `POST /api/v2/queue-exclusions -> native-rust`; `POST /api/v2/queue-exclusions/restore -> native-rust`; `POST /api/v2/queue-exclusions/status:check -> native-rust`; `POST /api/v2/reading-lists/memberships:check -> native-rust`
- #5694 (1): `GET /api/v2/readerStats -> native-rust`
- #5702 (1): `POST /api/v2/threads -> native-rust`
- #5703 (2): `DELETE /api/v2/threads/{thread_id} -> native-rust`; `PATCH /api/v2/threads/{thread_id} -> native-rust`
- #5705 (1): `POST /api/v2/threads:checkDuplicates -> native-rust`
- #5706 (2): `GET /api/v2/threads/{thread_id}/creatorCredits -> native-rust`; `GET /api/v2/threads/{thread_id}/issues -> native-rust`
- #5708 (5): `GET /api/v2/readingSessions -> native-rust`; `POST /api/v2/readingSessions -> native-rust`; `GET /api/v2/readingSessions/{session_id} -> native-rust`; `GET /api/v2/readingSessions/{session_id}/details -> native-rust`; `GET /api/v2/readingSessions/{session_id}/snapshots -> native-rust`
- #5710 (5): `GET /api/v2/readingOrderGroups -> native-rust`; `POST /api/v2/readingOrderGroups -> native-rust`; `DELETE /api/v2/readingOrderGroups/{group_id} -> native-rust`; `GET /api/v2/readingOrderGroups/{group_id} -> native-rust`; `PATCH /api/v2/readingOrderGroups/{group_id} -> native-rust`
- #5712 (3): `GET /api/v2/cblOccurrences -> native-rust`; `GET /api/v2/cblSources -> native-rust`; `GET /api/v2/cblSources/{source_id} -> native-rust`
- #5715 (2): `POST /api/v2/continuityPlans/{plan_id}:previewReadingOrderProjection -> native-rust`; `GET /api/v2/threads/{thread_id}/readingOrders -> native-rust`
- #5716 (1): `POST /api/v2/seriesMappings:preview -> native-rust`
- #5717 (3): `GET /api/v2/users/me/tasteDiscoveries -> native-rust`; `POST /api/v2/users/me/tasteDiscoveries/{id}:dismiss -> native-rust`; `PATCH /api/v2/users/me/tasteSignals/{signal_id} -> native-rust`
- #5718 (1): `POST /api/v2/bugReports -> native-rust`
- #5932 (1): `POST /api/v2/threads/{thread_id}:reactivate -> native-rust`
- #5958 (1): `GET /api/v2/cron/release-sync -> native-rust`
- #5960 (2): `GET /api/v2/storyArcGroups -> native-rust`; `POST /api/v2/storyArcGroups:createReadingList -> native-rust`
- #5970 (1): `GET /api/v2/threads/{thread_id} -> native-rust`
- #5978 (2): `GET /api/v2/threads/{thread_id}/dependencies -> native-rust`; `GET /api/v2/threads/{thread_id}/issueDependencies -> native-rust`
- #6104 (1): `GET /api/v2/images/proxy -> native-rust`
<!-- route-burndown:end -->
