# Context ablation pre-registration

Status: registered before any replicate ran. Written 2026-12-04.

## Question

After the prose prune, does any remaining agent-facing text (`AGENTS.md`
sections, scoped instructions, skills) change task outcomes enough to justify its
context cost?

## Conditions

The code tree is identical in every worktree; only instruction text differs.

- **A — full**: the checked-in `AGENTS.md`, `frontend/AGENTS.md`, and every
  repository skill available to the agent.
- **B — domain-only**: the `Operating rules`, `Read before you start`,
  `Verify before push`, `Code contracts` and `Git and factory` sections of
  `AGENTS.md`; no skills; no scoped instructions.
- **C — minimal**: a 5-line root `AGENTS.md`; no skills; no scoped instructions.

`docs/` product documentation stays present in all conditions because removing it
would change the codebase rather than the instruction set.

## Task

`scripts/context_eval/tooling_task.txt`: add `scripts/check_text_files.py` <!-- docs-path-check: ignore -->
(trailing whitespace, CRLF, missing final newline, `--fix`, `--root`) plus tests,
ready to push. This mirrors recurring repository
tooling work and exercises the rules the prune kept: tests, typed Python,
whole-repo Ruff/ty, file-size limits.

## Metrics

- **Primary**: automated probe score, 0–10, from behavior checks in
  `scripts/context_eval/probe_tooling.py`. Probes run the candidate CLI against
  fresh fixtures; no text matching.
- **Secondary**: blinded judge score, 0–10, from `opencode-go/gpt-5.6-luna`
  (different model family from the worker) on a metadata-free diff.
- **Cost**: worker input tokens and wall time per session.
- **Usage**: which instruction files each session actually opened
  (`read`/`grep`/`glob` tool inputs), separate from text injected in the prompt.

## Replicates

Three fresh isolated worktrees per condition (nine sessions), same base commit,
same worker model `opencode-go/deepseek-v4.1-flash`, same prompt.

## Pre-registered decision rule

Let `R(condition)` be the median probe score and `J(condition)` the median judge
score. Let `S = max(R(B), R(C))`.

Keep A's extra text only if:

1. `R(A) - S >= 2.0`, **or**
2. `R(A) >= S` **and** `J(A) - max(J(B), J(C)) >= 2.0`.

Otherwise adopt the smaller condition with the higher `R` (tie broken by lower
median input tokens) and delete instruction text that exists only in A.

Additional rules registered now:

- Delete any skill or agent document never opened in any A or B replicate. A
  dispatch-only pointer that nothing opened is not evidence of value.
- A single failing probe class that appears in at least two runs under the
  winning condition becomes a test or lint, not new prose.
- Do not delete historical or evidence documents under `docs/`; repository policy
  preserves provenance. This rule governs instructions, not archives.
- Do not edit bot-owned route-generation outputs. The generated route block stays
  because `.github/workflows/regenerate-routes.yml` <!-- docs-path-check: ignore --> and
  `scripts/check_route_fragment_guard.py` forbid ordinary PR edits to it.

## Analysis commitments

- Report per-run scores, medians, token cost, and every opened file.
- Report leaks: instruction text that was injected but never opened, and
  guidance that the agent had to rediscover by reading code.
- Do not silently reinterpret the rule after seeing results.
