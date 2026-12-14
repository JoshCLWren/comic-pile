# Contributing

Thanks for contributing to Comic Pile. This project values clear APIs, mobile-first UX, and approachable code. Please follow the checks below for any code change.

Participation in Comic Pile project spaces is also governed by the [Code of Conduct](CODE_OF_CONDUCT.md).

## Good first issues

Looking for a small, well-scoped starter task? Browse open issues labeled
[`good first issue`](https://github.com/JoshCLWren/comic-pile/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22).
These issues are sized for a first contribution and follow the same review, CI, and
merge flow described below.

## Pull requests and the factory

Open a ready-for-review PR from your fork or repository branch. Contributor,
local, and factory PRs all enter the same automated review, repair, CI, and merge
flow. You do not need to request factory enrollment or provide credentials.
Your commits and contributor credit remain intact. Enable **Allow edits from
maintainers** so the factory can push fixes to your PR branch.

Factory labels show the current next action: review, changes requested, CI, or
ready. Every new push requires review and checks for the new commit. Enrollment
alone never approves or authorizes merging your code. Fork CI runs without
repository secrets or permission to publish container images.

Do not create new GitHub issues or sub-issues for defects found during a PR
without explicit owner authorization. Record out-of-scope discoveries in the
existing issue or PR handoff.

## Pre-commit hook

The repository provides pre-commit and pre-push hooks. Install them once per
checkout with `bash scripts/install-git-hooks.sh` (see
[`docs/GIT_HOOKS.md`](docs/GIT_HOOKS.md)). The pre-commit hook automatically runs:
- Check for type/linter ignores in staged files
- Run the shared lint script (`scripts/lint.sh`)

The lint script runs:
- Python compilation and prohibited-ignore/`Any` checks
- JavaScript and frontend ESLint
- HTML lint when legacy HTML templates are present

It does **not** run Ruff or ty. CI runs the required full-repo pair:

```bash
ruff check .
ty check --error-on-warning
```

Path-filtered Ruff or ty is not a valid CI substitute. Run both after your last
Python edit and re-run after later edits. Warnings from ty fail the check,
including `redundant-cast`; do not recast a value after `isinstance` has already
narrowed it.

The hook will block commits containing `# type: ignore`, `# noqa`, `# ruff: ignore`, or `# pylint: ignore`.

To test the shared lint checks manually: `make githook` or `bash scripts/lint.sh`.
Run `ruff check .` and `ty check --error-on-warning` separately for Python changes.

## Never skip tests

Fix the test or the code that breaks it. Never skip, disable, weaken, or bypass a
test or hook (`--no-verify`), and never suppress a lint. Add a regression test
for every bug you fix.

## Development workflow

### Getting Started

1. Copy `.env.example` to `.env` and replace `SECRET_KEY` with a long random value.
2. Export the environment for the migration runner and native service (neither loads `.env`):

   ```bash
   set -a; . ./.env; set +a
   export RUST_ROLL_DATABASE_URL=postgresql://comicpile:comicpile_password@localhost:5435/comicpile
   export RUST_ROLL_JWT_SECRET="$SECRET_KEY"
   ```

3. Run `make setup` to install frontend dependencies, start local PostgreSQL, and apply migrations.
4. For Python tooling tests or git hooks, create the tooling environment with `uv venv && uv sync --all-extras`. This is not required to run the application.
5. Run `make dev` and open the app at `http://localhost:5173`. The native Rust API serves `http://localhost:8010`.
6. There is no seed command: register an account in the running app to create your first queue.

Production deploys run the same Rust migration runner (`native/migrate`) against
Neon before the Vercel deployment. It reads `MIGRATE_DATABASE_URL`, falling back
to `DATABASE_URL`, and accepts SQLAlchemy `+asyncpg`/`+psycopg` URL suffixes. The
Production Runtime Migrations CI job tests that runner; there is no Python
application runtime to install.

### API Development

- HTTP handlers live in `native/roll-service/src/`, registered per family in
  `native/roll-service/src/routes/<family>.rs` (`mount` for the inner router,
  `ingress` for the Vercel allowlist served by `api/native_api.rs`). Adding a route
  edits only its family file; `native/roll-service/src/lib.rs`, `native/roll-service/src/routes/mod.rs` and `api/native_api.rs` change
  only for a brand-new family or a non-dispatch ingress exception.
- Request/response types are Rust `serde`/`utoipa` DTOs. Generated native contracts
  (`native/contracts/{v2-runtime,same-path-runtime}.openapi.json`), `frontend/src/generated/openapi.ts`
  and `frontend/src/generated/nativeV2Client.ts` are gitignored build outputs. The one committed API file is the
  snapshot `frontend/src/generated/openapi.json`.
- Database access uses `deadpool-postgres`/`tokio-postgres`; shared pool and SQL
  helpers live in `native/roll-service/src/db.rs`.
- Add new client resources under `/api/v2/*`. Catalogue the operation in
  `docs/api/route-fragments/*.json`; new routes need no `vercel.json` change
  (one static catch-all forwards every `/api` request to Rust).
- After a DTO or route change, run `pnpm run generate:api-contract` and commit the
  snapshot, then run the Rust tests for the route module you changed.

### Route fragments and static Vercel routing

Contributors catalogue operations in `docs/api/route-fragments/*.json`
(residual operations not yet in a fragment live in
`docs/api/route-catalogue-baseline.json`; migrate them into fragments when
you touch their family). `scripts/route_inventory.mjs` derives the full
catalogue in memory at check time — there is no generated inventory, no
rewrite artifact, and no scheduled regeneration (#6752).

`vercel.json` is an ordinary reviewed source config on `main` for Vercel
deploy (do not gitignore it): exactly one `/api` catch-all forwards to the
single Rust function. Edit it in the same PR as any static-routing change
and run `node scripts/check_static_vercel_routing.mjs`. The
`route-fragment-guard` job rejects new action-shaped v2 routes without an
owner-approved exemption.

### Frontend Development

- Install deps:    `pnpm install --frozen-lockfile`
- Dev server:      `make dev` (starts Vite on :5173 and the native Rust API on :8010)
- Build:           `pnpm --filter frontend run build` (outputs to `static/react/`)
- Lint:            `pnpm --filter frontend run lint`
- Unit tests:      `pnpm --filter frontend exec vitest run <file>` (focused, no server needed)
- E2E tests:       from `frontend/`, run `pnpm run build`, then `BASE_URL=http://localhost:5173 pnpm exec playwright test <spec> --project=chromium` while `make dev` is running; after `make docker-test-up`, use `BASE_URL=http://localhost:8000` with the same focused Playwright command

React components live in `frontend/src/` as TypeScript/TSX. Style with Tailwind CSS (mobile-first, touch targets ≥44px).

### Database Migrations

```bash
# Create a new migration: append native/migrate/migrations/U<unix-seconds>__description.sql
# (`date +%s`; unique per migration — do not add new V<n> files, see native/migrate/README.md)
# (append-only; never edit an applied migration)

# Run migrations (refinery runner, comicpile-migrate)
make migrate  # or: cargo run --locked -p comicpile-migrate -- up
```

## Code quality standards

`python3 scripts/agent_check.py` selects and runs the gates for the files you
changed (`--dry-run` prints them). It covers the full-repo Ruff/ty pair,
`scripts/lint.sh`, Rust format/Clippy and the frontend lint/typecheck/build.
Beyond what the checks enforce:

- Use specific types instead of `Any` in type annotations.
- Run focused tests for changed logic: `cargo test -p comicpile-roll-service
  <filter>`, `pnpm --filter frontend exec vitest run <file>`, or
  `uv run python -m pytest tests/test_<name>.py`.
- Add a regression test for every bug fix; fix the code and the test together.
- Do not check in sample data or proprietary content.
- Do not narrate code with comments; prefer clear code and commit messages.


### Source file size limit

Source files must stay at or under 500 lines; `scripts/check_file_size.py` enforces this in CI and `scripts/lint.sh`. Existing oversize files are baselined per file in `.file-size-baseline/` and may not grow. Shrinking never fails the check, and you should not edit records in your PR: caps are lowered post-merge with `python3 scripts/check_file_size.py --lower`. Growth already present on the PR's base branch is allowed; any growth beyond it fails. See AGENTS.md for the full rule and exclusions.

## Testing guidelines

- Rust API behavior lives in `native/roll-service`; run `cargo test -p comicpile-roll-service <filter>` for one module or case. Full workspace suites run in CI unless explicitly requested.
- Frontend unit tests use Vitest (`pnpm --filter frontend exec vitest run <file>`); browser coverage uses Playwright specs in `frontend/src/test/`.
- Repository tooling tests live in `tests/` and run with focused `uv run python -m pytest tests/test_<name>.py`.
- Test both success and error paths, including ownership and auth failures.
- Frontend coverage thresholds are enforced in CI through `frontend/vitest.config.ts`; Python coverage thresholds are retired.

## Style guidelines

- Keep helpers explicit and descriptive (snake_case), and annotate public
  Python tooling functions with precise types.
- API validation and DTOs are Rust `serde`/`utoipa` types; database access is
  asynchronous Rust through `deadpool-postgres`/`tokio-postgres`.
- Follow PEP 8 spacing (4 spaces, 100-character soft wrap) for Python tooling.

## Branch workflow

- Branch from `main` with a descriptive name (`git checkout -b fix/queue-reorder`).
- Open a ready-for-review PR against `main`; do not open draft PRs unless asked.
- The `make create-phaseX` / `make merge-phaseX` targets are historical leftovers
  from the original nine-phase build and are not part of the current flow.

## Pull request guidelines

- Use imperative, component-scoped commit messages (e.g., "Add thread creation API endpoint")
- Bundle related changes per commit
- PR summary should describe user impact and testing performed
- Attach screenshots when UI is affected
- Ensure all tests pass and coverage is maintained
- Do not add or edit changelog Markdown as part of implementation delivery. User-facing release notes are published after merge by the dedicated release writer to the database-backed release ledger. Release-note publication or reconciliation delays do not block an otherwise-ready implementation PR.

### Merge gate (agent-authored PRs)

This is the only pre-merge process rule (#3561). Every agent-authored pull
request — Cursor cloud agents and factory workers — may merge only when both
are true for the **exact current head**:

1. One thorough code review by a model that did **not author the current
   head**. A review by the head's author model does not count. A model that
   authored only an earlier head may review (owner decision, 2026-11-24). A
   review recorded against a previous SHA does not count after the head moves.
2. CI is green on that head.

There are no extra pre-merge QA, preview, smoke, or migration-rehearsal
steps. Do not add a `factory:approved` label; controller provenance is the
authority.

The review controller writes those models as `github-actions[bot]` comments.
It records the author model from the factory roster when the producing worker
records the head, and the reviewer model when it launches and interprets an
independent factory review. Cursor cloud-agent ids (`bc-…`) in a PR footer
are a distinct identity token, not a substitute for the controller marker.

Only `github-actions[bot]` model markers count. OWNER/MEMBER/COLLABORATOR
comments — including Cursor agents posting as the repository owner — cannot
satisfy the gate. Two author markers for one head that disagree exclude
every model they name.

Markers (entire comment body, written only by the controller):

- Author:
  `<!-- comic-pile-agent-model-author-v1:pr-<n>:head-<sha>:model-<model>:agent-<author-id> -->`
- Reviewer:
  `<!-- comic-pile-agent-model-review-v1:pr-<n>:head-<sha>:author-<author-model>:reviewer-<reviewer-model>:author-agent-<author-id>:reviewer-agent-<reviewer-id>:verdict-approve -->`

The reviewer agent id must differ from the author agent id. Model comparison
uses the model family: a leading `cursor-` prefix and effort/speed suffixes
(`none`, `minimal`, `low`, `medium`, `high`, `xhigh`, `max`, `thinking`,
`fast`) are stripped, so `cursor-grok-4.6-high-fast` and `cursor-grok-4.6-low`
are the same model.

The factory merge drain refuses the PR when the reviewer model authored the
current head, the review SHA is stale, or required CI is red. Every model the
head's author records name is excluded, even when the records disagree. A
sync merge of `main` carries the author of the commit it merged into. A head
with no author record (a human push) excludes no model. Where agent IDs match
but the executed reviewer model differs, the 2026-11-24 current-head model rule
controls; reviewer-worker identity alone is not the exclusion.
