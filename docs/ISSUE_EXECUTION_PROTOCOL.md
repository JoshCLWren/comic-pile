# Execution protocol for GitHub issues

This document is the mandatory operating procedure for agents executing GitHub issues in Comic Pile, including local OpenCode agents.

## Autonomous factory policy

Workers operating as part of the autonomous software-delivery factory must also read and follow [docs/AUTONOMOUS_FACTORY_POLICY.md](./AUTONOMOUS_FACTORY_POLICY.md).

For autonomous factory runs, that policy is the canonical source for backlog selection, lifecycle, and claims. It is also the canonical source for review of the current commit, merges that wait for required checks, the draft-PR prohibition, and CI-assisted repair loops. It overrides contradictory generic instructions in this file or `AGENTS.md`.

Repository engineering rules still apply. Factory workers may not skip tests, weaken required checks, bypass hooks, add linter suppressions, violate async PostgreSQL requirements, or misrepresent CI evidence as local evidence.

## Source of truth

- The GitHub issue records the independently executable scope and acceptance criteria. The owner's latest explicit objective and product decisions take precedence over narrower assistant-authored issue text. Preserve and reconcile any divergence under `docs/OBJECTIVE_FIRST_ENGINEERING_CONTRACT.md`.
- GitHub issues, labels, links, bodies, and durable comments are the source of truth for priority, status, dependencies, claims, and blockers.
- A linked local plan file guides implementation details but cannot invent owner requirements, narrow the requested final behavior, or waive required repository engineering checks.
- `AGENTS.md` is mandatory for repository engineering constraints.
- `docs/OBJECTIVE_FIRST_ENGINEERING_CONTRACT.md` governs the definition of objective completion, PR size, real activation, and handoffs.
- [docs/AUTONOMOUS_FACTORY_POLICY.md](./AUTONOMOUS_FACTORY_POLICY.md) is mandatory and takes precedence for autonomous factory lifecycle behavior.

## Before you change code

1. Read the selected issue, the relevant `AGENTS.md`, and this protocol. When the autonomous policy applies, read it too.
2. Read all durable context that affects the contract. This includes top-level comments, submitted reviews, and current inline review threads. It also includes claims, verdicts, commits, and current CI.
3. Confirm dependencies are complete or explicitly non-blocking.
4. Inspect the named files, surrounding data flow, and existing tests before you edit.
5. Claim work using the current factory claim protocol before implementation.
6. Do not broaden scope. When coherent issue completion requires a discovered defect, include it. Otherwise, leave it out. The [Rust-cutover backlog freeze](AUTONOMOUS_FACTORY_POLICY.md#owner-directed-rust-cutover-backlog-freeze-2026-11-15) prohibits new issues or sub-issues without explicit owner authorization. Record out-of-scope discoveries in the existing issue or PR handoff.

Autonomous factories must not claim issues labeled `epic` or `prd`, and must not claim an issue whose body contains `<!-- factory-execution:manual-only -->`. Those issues are human/interactive coordination, acceptance, architecture, destructive-authorization, or similar decision points. A narrow implementation child can belong to a domain under an architecture hold. That child may remain executable, but only when it has an explicit frozen contract. The factory implements that contract exactly, does not reinterpret the architecture, and does not lift or close the governing hold.

## Required plans

For an issue that has the explicit `Planning required` mark:

1. Create `docs/issue-plans/<issue-number>.md` before implementation.
2. Identify files, current flow, risks, implementation steps, tests, verification commands, migrations, authorization changes, API contract changes, and rollback strategy.
3. Add a compact GitHub comment linking the plan.
4. Begin the implementation only after the plan exists.

Do not create planning-only pull requests unless the issue itself requests documentation.

## During the implementation

- Choose the PR boundary that best balances reviewability, merge conflicts, rollback and end-to-end delivery speed. Coherent small PRs and coherent large PRs are both valid.
- A split PR must identify the owner's original requested outcome and the behavior still missing. An intermediate scope never changes the completion standard of the original objective.
- Do not delete, weaken, skip, quarantine, or conditionally disable meaningful tests.
- Do not use `--no-verify`, `# noqa`, `# type: ignore`, or equivalent suppressions to force green.
- Preserve unrelated working-tree changes.
- Follow the repository's async-only PostgreSQL rule in application code.
- Add regression coverage for the reported failure and important failure paths.
- Resolve conflicts semantically after you inspect overlapping work.

## Chromium discovery

The repository runs daily Chromium discovery to surface reproducible product defects. Discovery failures must preserve traces, screenshots, video, JSON results, backend logs, and run metadata. Attach reproducible evidence to the existing canonical issue or PR. Do not create a new bug issue without explicit owner authorization. Ordinary factories do not launch the complete discovery suite. They consume already-admitted executable issues through normal selection.

## Validation

Run focused checks that directly exercise the change. Let configured CI carry expensive broad validation when the autonomous policy permits it.

Common frontend checks include:

```bash
cd frontend && pnpm run lint
cd frontend && pnpm run typecheck
cd frontend && pnpm run build
cd frontend && pnpm exec vitest run <changed-behavior-test-files>
```

Common backend checks include:

```bash
cargo check --workspace
cargo test -p comicpile-roll-service <focused-filter>
ruff check .
ty check --error-on-warning
uv run python -m pytest tests/<focused-test-file>.py
```

Path-filtered ruff or ty is not a valid CI substitute. `ruff check` alone is not Python validation. CI runs `ty check --error-on-warning` against the whole repo, so ty warnings such as `redundant-cast` fail the required type-check job. After `isinstance(x, T)`, do not `cast(T, x)` again. Re-run the full-repo pair after every later Python edit.

## Review feedback

Every push revalidates current-head CI and unresolved findings. Approval and review evidence remain durable until an explicit later rejection.

Greptile is optional. The owner can turn it off when OSS credits are not available.
Its absence, quota notices, confidence score, or acknowledgement must not block
delivery or trigger repeated review requests. Use the canonical independent
factory review of the current commit (semantic and acceptance) and the required CI checks. Existing
actionable Greptile findings still require fixes or evidence-backed rebuttals.
Missing GitHub review data remains a retry, not evidence of no findings.

Before pass, readiness, or merge, inspect the current commit SHA, submitted reviews, and every current inline review thread. For each actionable finding, do one of these: fix it, show that a specific later change made it outdated, or rebut it with concrete evidence. Non-actionable status noise such as summaries, rate-limit notices, release notes, and optional finishing-touch suggestions does not block readiness.

An unresolved actionable correctness, security, ownership, data-integrity, migration, concurrency, recovery, or test-validity finding blocks readiness and merge.

## Pull-request rules

- Open pull requests ready for review by default.
- Never create a draft pull request unless Josh explicitly requests a draft.
- Use a closure keyword only when merge will truthfully satisfy the complete issue.
- State remaining owner-objective work truthfully whenever a PR is an intermediate deliverable. Neither metadata nor a follow-up issue is evidence that the original objective is complete.
- PR metadata, comments, labels, and review prose are not substitutes for implementation.

## Merge rules

Autonomous factory workers may merge after they verify every required check in [docs/AUTONOMOUS_FACTORY_POLICY.md](./AUTONOMOUS_FACTORY_POLICY.md) for the current commit SHA.

The worker must verify that the PR is open, non-draft, conflict-free, mergeable, and green on every required check. The PR must also be complete for its declared scope, safe to integrate, and free of unresolved actionable review findings. The merge operation must include the expected current commit SHA.

Never enable auto-merge. Never merge a moved or unverified head.

Non-factory agents need Josh's explicit authorization before they merge. Equivalent standing authorization from Josh in the active conversation also counts.

## Issue lifecycle

1. **In progress**: the implementation moves forward.
2. **Validation**: focused checks and CI run on the current commit, or they are complete.
3. **Integration ready**: review of the current commit, required checks, feedback accounting, mergeability, and metadata are complete.
4. **Done (issue)**: the PR merged. The worker verified the acceptance criteria of the issue. The worker closed the issue truthfully. **Done (original user objective)** requires deployed/active functionality with end-to-end proof on the intended real path. A completed child issue or merged PR alone never closes a broader objective.

A green or ready PR must not monopolize a worker. When another executable issue exists, preserve state and return to backlog selection.

## Product acceptance for parent PRDs and epics

Parent PRDs and epics are not autonomous factory implementation or acceptance targets. The interactive agent reconciles evidence and closes satisfied parents. Follow the evidence and browser handoff guidance in `docs/PRODUCT_ACCEPTANCE_PROTOCOL.md` before you request any fresh live check.

Factories may implement explicitly scoped child issues and may produce focused evidence that a human/interactive acceptance run can later use. They must not select the parent or label it `ralph-status:done`. They must not post the final `<!-- product-acceptance:v1 -->` verdict as the deciding authority. They must not close the parent on their own integrated acceptance judgment.

Child closure alone does not satisfy parent acceptance. Factory metadata must not close a parent solely because sub-issue completion reaches 100%.

See [`docs/PRODUCT_ACCEPTANCE_PROTOCOL.md`](PRODUCT_ACCEPTANCE_PROTOCOL.md) for the full protocol.

## Required final issue comment

Before you close an issue, add a concise durable comment with these items:

- what changed, with relevant file paths
- which acceptance criteria you verified
- the tests and commands that ran, and whether the evidence is local or from CI
- the merge SHA or PR number
- any legitimate follow-up issue numbers

Then close the issue as completed only when the contract is actually satisfied.
