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
- **Verify the console before trusting it.** The installed `baste` is a build of
  the Rotisserie checkout at install time, not a live view. Before believing any
  `baste` error, hang or rejected argument, check the build's provenance
  (`baste --version`, and the install check in `baste doctor`); a build that
  cannot say what it came from is stale. Refresh with
  `git -C <rotisserie> checkout main && git -C <rotisserie> pull --ff-only` and
  `uv tool install --reinstall --offline <rotisserie>`. A stale build is not
  factory state. Leave that checkout clean on `main`; run lanes in worktrees.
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
| New action-shaped v2 routes need an owned exemption | `python3 scripts/check_route_fragment_guard.py` |
| Exactly one static Vercel API catch-all to the Rust function | `node scripts/check_static_vercel_routing.mjs` |
| Only API file committed: `frontend/src/generated/openapi.json`. On conflict never hand-merge it; run `pnpm run generate:api-contract` from the merged Rust source in the same PR | `pnpm run check:api-contract` |
| Docs links, anchors, stale runtime claims, root sprawl | `python3 scripts/check_markdown_docs.py`, `node scripts/check_doc_code_paths.mjs` |
| No ad-hoc overlays; dialogs/menus use approved primitives | `frontend/src/unit/OverlayConformance.test.tsx` |
| Frozen changelog is not edited | `python3 scripts/check_agent_context.py --base origin/main` |
| Agent-instruction size and duplication | `python3 scripts/check_agent_context.py` |

`vercel.json` is a reviewed source config: Vercel forwards every `/api`
request to the single Rust function (`api/native_api.rs`) via one static
catch-all, and Axum owns routing. There is no generated route inventory,
rewrite artifact, or scheduled regeneration; the operation catalogue is
derived in memory from `docs/api/route-fragments/*.json` plus the residual
`docs/api/route-catalogue-baseline.json` (see `scripts/route_inventory.mjs`).

`docs/changelog.md` and `docs/changelog.d/` are frozen provenance. Release notes
publish after merge from the release ledger; a publication delay never blocks an
implementation PR.

## Lint changes

Land a rule and its necessary fixes together. No new baselines, generated
exemptions, waivers, or per-file cleanup campaigns. A green comparison
against old debt cannot establish zero findings. Run the committed Oxlint
configuration directly across the repository.
Keep unrelated product work independent of this cleanup.

## Design for parallel work

Many agents work this repository at once, so a change that every branch must
edit in one shared file is a merge conflict waiting to happen. Question the
sharing before you add coordination. Prefer, in order: eliminate the redundant
copy; derive it from one canonical source; co-locate the declaration with the
code it describes; distribute it into one file per area in a discoverable
directory; coordinate (locks, ordering, owners) only when none of these work.
Success is collisions that never happen, not better ways to resolve them.
Worked examples:
[lint exemptions](https://github.com/JoshCLWren/comic-pile/issues/6891), [E2E inventory](https://github.com/JoshCLWren/comic-pile/issues/6892),
[route debt baselines](https://github.com/JoshCLWren/comic-pile/issues/6893), [threads route fragment](https://github.com/JoshCLWren/comic-pile/issues/6894),
[route registration](https://github.com/JoshCLWren/comic-pile/issues/6895), [ingress tests](https://github.com/JoshCLWren/comic-pile/issues/6896),
[frontend query keys and cache effects](https://github.com/JoshCLWren/comic-pile/issues/6897).

## API version is not implementation language

`v1` / `v2` in a path is a contract version, not a runtime. Before changing an
operation, trace its exact method and path, current ingress, generated contract,
real callers, and SQL/transaction behavior. A Rust cutover keeps the same URL and
wire contract. Never redirect `/api/v1/...` to `/api/v2/...` as a shortcut.
Verify the real caller with focused tests. Reuse deployment and CI evidence.
Only repeat a live request for behavior that depends on production. Follow
the evidence and Muse guidance in `docs/PRODUCT_ACCEPTANCE_PROTOCOL.md`.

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
- Adding a frontend route is one declaration in `frontend/src/routes/*Routes.ts`
  (path, loader, layout, SEO classification, nav placement); `App.tsx`,
  `routeSeo.ts`, `robots.txt`, the sitemap and the nav derive from it. The SEO
  tests and `scripts/check_static_vercel_routing.mjs` guard the derivations.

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
`docs/e2e-behavior-inventory/` (one fragment per area).

DB-backed Rust HTTP tests need `RUST_ROLL_TEST_DATABASE_URL`; never point it at
production or a shared database. Migrations are append-only files under
`native/migrate/migrations/`: name new ones `U<unix-seconds>__slug.sql`
(`date +%s`; unique per migration, never pre-allocate the next sequential
number — see `native/migrate/README.md`). A migration that depends on an
unlanded migration must carry a later number than its dependency.

## Git and factory

Branch from `main`; imperative, component-scoped commit messages. Apply the
factory label state machine in `docs/AUTONOMOUS_FACTORY_POLICY.md` automatically
and leave exactly one next-action owner label. Never wait for the user to request
routine label corrections.

GitHub HTTPS auth: run `bash scripts/setup-git-auth.sh` once per session before
pushing. It configures a git credential helper from the `GITHUB_TOKEN` secret and
stores no token value in any file.

## Deployed route summary

Vercel routes every `/api` request to the one Rust function
(`api/native_api.rs`) via the static catch-all in `vercel.json`; API version
is not implementation language. The per-operation catalogue is derived in
memory by `scripts/route_inventory.mjs` (`deriveInventory`) from
`docs/api/route-fragments/*.json` plus
`docs/api/route-catalogue-baseline.json`, and the live census
(`scripts/generate_live_route_census.mjs --check`) derives owners/consumers
from the real router. There is no generated inventory to refresh.
