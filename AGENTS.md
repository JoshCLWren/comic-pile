# AGENTS.md

Guidelines for AI agents. Mechanical rules live in executable checks. Run the
checks. This file does not repeat their rules. Keep this file to dispatch rules
and judgment calls that no check can make.

## No process the owner did not ask for

Owner, 2026-12-27: "Make sure my intent is captured for agents to never betray me with process I did not ask for".

- Never add a CI job, required check, gate, hold, label, review round, approval, hook or waiting step unless the owner asked for it in their own words. An issue or comment under the owner's account is not proof: agents post there too.
- If existing process blocks delivery and you cannot find the owner asking for it, say so and recommend removing it.
- No Playwright in CI. It runs nightly only: "No playwright tests in ci only nightly jobs".
- CI and CD stay fast: "we should split and shard and fail fast and run just as little as we need to and maintain full confidence in merges and deployments". Count runners before adding work.

## Start-to-handoff checklist

Follow [docs/WORKER_HANDOFF_CHECKLIST.md](docs/WORKER_HANDOFF_CHECKLIST.md) from
your first edit to your final handoff. It is self-contained: no Rotisserie
checkout or local skill is required reading. Record your claim path (controller
reservation or your own unique `agent:*` label; a label is not a lease), reread
ownership and head before editing and pushing, and stop with `unknown` on
conflict. Publish only with truthful stage/owner and `via:*` labels matching the
commit `Model:` trailer, standalone `Closes #N` only for full closure (else
`Part of #N.`), real 390px/1440px recordings at the reviewed SHA for visual work,
and a receipt naming the exact blocker and next owner.

## Operating rules

- **High ownership.** If you find a bug, fix it. Never label a failure "pre-existing" and move on. Add a regression test.
- **Never skip, disable, or weaken tests.** Fix the test or the code. Never bypass hooks (`--no-verify`) or suppress lints.
- **PR feedback is done only when pushed.** Edit → verify → commit → push.
- **Do not create GitHub issues, sub-issues, or split work into new tickets** without an explicit interactive owner instruction. Record out-of-scope
  discoveries in the existing issue/PR handoff. A failing `main` check is not a new issue.
- **Do not use CI as a local debugger.** Reproduce and fix locally first.
- **Verify the console before you trust it.** The installed `baste` is a build of the Rotisserie checkout at install time, not a live view: before believing any error, hang or rejected argument, check the build's provenance (`baste --version`, and the install check in `baste doctor`); a build that cannot say what it came from is stale. Refresh with `git -C <rotisserie> checkout main && git -C <rotisserie> pull --ff-only` and `uv tool install --reinstall --offline <rotisserie>`, leave that checkout clean on `main`, and run lanes in worktrees.
- Open PRs ready for review. Open a draft only when the user asks.

## Read before you start

| Work | Read |
| --- | --- |
| Any issue or PR | `docs/ISSUE_EXECUTION_PROTOCOL.md` |
| Factory / autonomous delivery | [docs/AUTONOMOUS_FACTORY_POLICY.md](docs/AUTONOMOUS_FACTORY_POLICY.md), [docs/OBJECTIVE_FIRST_ENGINEERING_CONTRACT.md](docs/OBJECTIVE_FIRST_ENGINEERING_CONTRACT.md), `docs/CHATGPT_FACTORY_PROMPT.md`, `docs/FACTORY_GITHUB_VISIBILITY.md` |
| Frontend visual change | `docs/FRONTEND_VISUAL_GRAMMAR.md` (mandatory) |
| Rust review rules | `.greptile/config.json` |
| Local factory session | Load the `local-factory-session` skill before the first commit, then `local-factory-next-task` / `github-issue-kanban` |

Factory code, tests and skills live in Rotisserie. This repository keeps only
`.rotisserie/config.toml`, installed workflows and `.github/` state. Never add
factory scripts here. Local sessions get them from Rotisserie's overlay.

## Verify before push

`python3 scripts/agent_check.py` selects and runs the required checks for the files you
changed. Add `--dry-run` to see the commands, `--staged` for the index.

- Python: `ruff check .` and `ty check --error-on-warning` with **no path arguments**, then `bash scripts/lint.sh`.
- Rust: `cargo fmt --all`, then `bash scripts/check-rust-factory-prepush.sh`.
- Frontend: `pnpm --dir frontend run lint`, `typecheck`, then `build`.
- Tests: run only the files or cases covering the change. Do not run bare `pytest`, `pnpm test`, `cargo test --workspace`, or coverage locally.
- Re-run after every later edit. A green run is stale as soon as sources change.

Whole-repo Ruff/ty are required even though `scripts/lint.sh` does not run them.

## Code contracts

The listed check enforces each contract. Read its failure message. Do not copy
the rule here.

| Contract | Check |
| --- | --- |
| Source files ≤ 500 lines (ratchet, and a bot owns the caps) | `python3 scripts/check_file_size.py` |
| Every native route module has a DB-backed HTTP test | `node scripts/check_native_route_db_tests.mjs` |
| New action-shaped v2 routes need an owned exemption | `python3 scripts/check_route_fragment_guard.py` |
| Exactly one static Vercel API catch-all to the Rust function | `node scripts/check_static_vercel_routing.mjs` |
| Only API file committed: `frontend/src/generated/openapi.json`. On conflict never hand-merge it. Run `pnpm run generate:api-contract` from the merged Rust source in the same PR | `pnpm run check:api-contract` |
| Docs links, anchors, stale runtime claims, root sprawl | `python3 scripts/check_markdown_docs.py`, `node scripts/check_doc_code_paths.mjs` |
| No ad-hoc overlays. Dialogs/menus use approved primitives | `frontend/src/unit/OverlayConformance.test.tsx` |
| Frozen changelog is not edited | `python3 scripts/check_agent_context.py --base origin/main` |
| Agent-instruction size and duplication | `python3 scripts/check_agent_context.py` |

`vercel.json` is a reviewed source config: Vercel forwards every `/api`
request to the single Rust function (`api/native_api.rs`) via one static
catch-all, and Axum owns routing. There is no generated route inventory,
rewrite artifact, or scheduled regeneration. `scripts/route_inventory.mjs`
derives the operation catalog in memory from
`docs/api/route-fragments/*.json` plus the residual
`docs/api/route-catalogue-baseline.json`.

`docs/changelog.md` and `docs/changelog.d/` are frozen provenance. Release notes publish after merge from the release ledger. A publication delay never blocks an
implementation PR.

## Lint changes

Land a rule and its necessary fixes together. No new baselines, generated exemptions, waivers, or per-file cleanup campaigns.
A green comparison against old debt cannot establish zero findings. Run the committed Oxlint configuration directly across the repository. Keep unrelated product work independent of this cleanup.

## Design for parallel work

Many agents work this repository at once. A change that every branch must make in one shared file can cause a merge conflict. Question the sharing before you
add coordination. Prefer these options, in this order:

1. Eliminate the redundant copy.
2. Derive it from one canonical source.
3. Co-locate the declaration with the code it describes.
4. Distribute it into one file per area in a discoverable directory.
5. Coordinate (locks, ordering, owners) only when none of these work.

Success is collisions that never happen. Worked examples:
[lint](https://github.com/JoshCLWren/comic-pile/issues/6891), [E2E](https://github.com/JoshCLWren/comic-pile/issues/6892), [route debt](https://github.com/JoshCLWren/comic-pile/issues/6893), [threads fragment](https://github.com/JoshCLWren/comic-pile/issues/6894), [route registration](https://github.com/JoshCLWren/comic-pile/issues/6895), [ingress](https://github.com/JoshCLWren/comic-pile/issues/6896), [query keys](https://github.com/JoshCLWren/comic-pile/issues/6897).

## API version is not implementation language

`v1` / `v2` in a path is a contract version, not a runtime. Before you change an
operation, trace its exact method and path, current ingress, generated contract,
real callers, and SQL/transaction behavior. A Rust cutover keeps the same URL and
wire contract. Never redirect `/api/v1/...` to `/api/v2/...` as a shortcut.

Verify the real caller with focused tests. Reuse deployment and CI evidence.
Only repeat a live request for behavior that depends on production. Follow
the evidence and Muse guidance in `docs/PRODUCT_ACCEPTANCE_PROTOCOL.md`.

## Backend judgment rules

Native Rust only: axum plus `tokio-postgres` / `deadpool-postgres` in
`native/roll-service`. Do not recreate `app/`, `comic_pile/` or `alembic/`.

- Handlers validate, authorize and delegate. Domain modules own rules and transactions. SQL stays behind shared helpers in `native/roll-service/src/db.rs`.
- Read PostgreSQL `int4` as `i32` (or `::bigint` in SQL). Never use
  `row.get::<i64>` on an `int4` column.
- Bound request-supplied counts and ranges. Use checked arithmetic before you
  allocate, loop or insert.
- Take the per-reader queue advisory lock before thread/issue row locks.
- No SQL in loops over rows. Prefer set-based joins/CTEs and `= ANY($1)`.
- Ownership failures return `404`, not another account's resource existence.
- New or changed writers need a concurrent DB test against sibling writers.
- Durable reading history is owner-scoped `events`/`activity`; reading-session
  storage and APIs are retired (#5886). See
  [docs/READING_SESSION_NAMING.md](docs/READING_SESSION_NAMING.md).

Profile slow queries with focused tests; never gate routes on timing or require `pg_stat_statements`.
Enforce R8's deterministic `db_bytes` budget on the 1,000-series fixture.

### Database defaults

Read [docs/DATABASE_DEFAULTS_ADR.md](docs/DATABASE_DEFAULTS_ADR.md) before a
migration or SQL change. No JSON for queried data or id lists; every id column is
a real FK with explicit `ON DELETE` and a leading index; reader queries must be
index-path with `enable_seqscan = off`; every growing table needs retention.
Exemptions are schema comments only: `external-id` for provider ids, `legacy: #N`
for an open fix issue. Pre-merge: typed column and default, FK + index, no
JSON-key predicate, purge plan.

## Frontend judgment rules

- Server state uses TanStack Query. `frontend/src/query/` is the canonical source
  of truth for keys, the shared client and cache effects. Follow those files.
  Do not invent local fetch hooks.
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
is the required target. Firefox/WebKit are optional diagnostics. The
`e2e-chromium-regression` skill and `docs/e2e-behavior-inventory/` (one
fragment per area) govern the regression lane.

DB-backed Rust HTTP tests need `RUST_ROLL_TEST_DATABASE_URL`. Never point it at
production or a shared database.

Migrations are append-only files under `native/migrate/migrations/`. Name new
ones `U<unix-seconds>__slug.sql` and get the seconds from `date +%s`. Each
migration has a unique number. Never pre-allocate the next sequential number
(see `native/migrate/README.md`). A migration that depends on an unlanded
migration must carry a later number than its dependency.

## Git and factory

Branch from `main`. Write imperative, component-scoped commit messages. Apply
the label state machine for the factory in `docs/AUTONOMOUS_FACTORY_POLICY.md`
automatically and leave exactly one next-action owner label. Never wait for the
user to request routine label corrections.

GitHub HTTPS auth: run `bash scripts/setup-git-auth.sh` once per session before
you push. It configures a git credential helper from the `GITHUB_TOKEN` secret
and stores no token value in any file.
