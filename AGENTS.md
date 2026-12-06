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

- Live v2 operations: 193 (193 native-rust + 0 python-fastapi).
- Native ingress: `/api/native_api.rs` (via `vercel.json`).
- Python surface: 12 ops (v1 12 + unversioned 0); v1: 0 live / 0 migrated (shadowed); unversioned: 0 live / 0 migrated (shadowed); remaining methods use explicit Python exceptions.
- Catch-all: `/api(?:/.*)? -> /api/native_api.rs` (Rust JSON 404).
- Full-surface inventory (v2, v1, unversioned, catch-all), per-operation callers and cutover owners: see `docs/api/v2-route-inventory.json` (authoritative).
<!-- route-burndown:end -->
