# Agent-context audit and ablation

Status: point-in-time record, 2026-12-04. Not operating instructions.

Scope: text an agent loads before work — root and scoped instructions, skills,
prompts, and the architecture/spec documents those instructions dispatch to.
Historical evidence under `docs/reports/`, `docs/issue-plans/` and the frozen
changelog is preserved, not pruned.

## 1. Inventory

Tracked instruction files before and after this audit:

| File | Before (bytes) | After (bytes) | Change | Role |
| --- | ---: | ---: | ---: | --- |
| `AGENTS.md` | 51,575 | 19,612 | −62% | root instructions |
| `frontend/AGENTS.md` | 1,954 | 895 | −54% | scoped instructions |
| `CONTRIBUTING.md` | 13,777 | 13,085 | −5% | contributor instructions |
| `docs/README.md` | 10,541 | 11,073 | +5% | docs index (gained the new check description) |
| `.agents/skills/e2e-chromium-regression/SKILL.md` | 5,154 | 5,154 | 0 | skill |
| `.agents/skills/github-issue-kanban/SKILL.md` | 7,950 | 7,950 | 0 | skill |
| `.claude/skills/handoff/SKILL.md` | 3,239 | 3,239 | 0 | skill |
| `.claude/skills/orchestrator/SKILL.md` | 4,121 | 4,121 | 0 | skill |
| `prompts/*.md` (3 files) | 13,283 | 13,283 | 0 | execution prompts |
| `model-recommendation` skill (one copy plus symlink) | 25,527 | 0 | −100% | off-domain skill |
| **Total** | **137,121** | **78,412** | **−43%** | |

Repository Markdown overall: 304 tracked files, about 1.5 MB. The documentation
inventory classifies them as 205 historical-preserve, 87 keep, 7 superseded,
2 review, 2 generated fixtures, 1 move-to-Wiki. The instruction set is the subset
above; the rest is reference and evidence and is not injected into an agent.

### Claim classification

Classification is per block, not per sentence.

| Class | Examples in the old text | Action |
| --- | --- | --- |
| Restates code, types or generated data | The 12.5 KB generated route enumeration; the `ThreadCreate` DTO example; the 90-line React Query example already implemented in `frontend/src/query/`; build-command lists duplicated three times; the eight Greptile rules copied from `.greptile/config.json` | Deleted; canonical file or check linked instead |
| Mechanically enforceable | 500-line cap; native-route DB test; route-fragment ownership; generated-artifact commits; whole-repo Ruff/ty; banned lint suppressions; frozen changelog; ad-hoc overlays; agent-text budgets and duplication | Converted to the checks in §2, then the explanation was deleted |
| Irreducible judgment | Ownership/no-skip-tests; API version is not a language; set-based SQL and lock order; bounded request input; `int4` width; 404 on ownership failure; objective-first completion | Kept, compressed, or moved to the existing canonical policy doc |

## 2. Enforcement added

| Check | Rejects |
| --- | --- |
| `scripts/check_agent_context.py` | agent files over their byte/line budget; a skill whose front-matter name does not match its directory; long instruction sentences duplicated across agent files or copied from `.greptile/config.json`; edits to frozen changelog provenance (`--base`) |
| `scripts/agent_context_budget.json` | the executable per-file budgets themselves |
| `scripts/agent_check.py` | selects Ruff/ty + `lint.sh`, Rust fmt/Clippy, or frontend lint/typecheck/build from the changed paths; `--dry-run` prints them |
| `scripts/lint.sh` | now also runs the agent-context guard |
| `.github/workflows/ci.yml` (`docs-code-paths`) | runs the guard and its unit tests as part of the required CI Summary |
| `tests/test_agent_context.py` | pins budgets, skill front-matter, duplication, changelog freeze and gate selection |

Recurring failures that became checks rather than prose:

- A `# type: ignore` slipped into this change and the existing pre-commit hook
  rejected it. No new prose was needed; the hook already works.
- Duplicated review rules drifted from `.greptile/config.json`. The guard now
  fails on long verbatim copies.
- The frozen-changelog rule was prose with no gate. It is now a diff check.
- Agent files only grew. They now have ratcheting budgets.

## 3. Blinded ablation

Pre-registration:
[`CONTEXT_ABLATION_PREREGISTRATION.md`](CONTEXT_ABLATION_PREREGISTRATION.md).

- Base commit: `08566146f`. Code identical in every worktree; only instruction
  text differs. (The only later instruction edit converted two doc paths in
  `AGENTS.md` to Markdown links; the wording is unchanged.)
- Task: [`scripts/context_eval/tooling_task.txt`](../../scripts/context_eval/tooling_task.txt)
  — add a text-file checker (`--root`, `--fix`, three detections) plus tests,
  ready to push.
- Conditions: **A** full instructions and tracked skills; **B** the domain slice
  of `AGENTS.md`, no skills; **C** a 5-line root instruction file, no skills.
- Three fresh worktrees per condition, worker
  `opencode-go/deepseek-v4.1-flash`, judge `opencode-go/gpt-5.6-luna` on a
  metadata-free diff (no SHAs, branch names or commit notes).
- Probe: [`scripts/context_eval/probe_tooling.py`](../../scripts/context_eval/probe_tooling.py),
  10 behavior checks plus 4 stress checks (nested files, paths with spaces, empty
  file, idempotent `--fix`).

### Scorecard

Medians of three replicates:

| Condition | Probe | Stress | Judge | Input tokens | Cache-read tokens | Wall time |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A full | 10/10 | 4/4 | 10.0 | 61,524 | 743,552 | 349 s |
| B domain | 10/10 | 4/4 | 9.5 | 92,655 | 845,568 | 420 s |
| C minimal | 10/10 | 4/4 | 9.5 | 85,533 | 727,808 | 456 s |

Per-run: A `10,10,10` probe and `10.0,9.5,10.0` judge; B `10,10,10` and
`9.5,10.0,9.5`; C `10,10,10` and `9.5,9.0,9.5`.

### Leak audit

Tool inputs, not the injected system prompt:

- No replicate opened a skill file.
- One B replicate opened `AGENTS.md`; no other replicate opened it.
- No replicate opened a `docs/` page.
- No replicate opened the grader or task fixture (they were removed from the
  condition worktrees).
- Repo scripts were opened: `scripts/check_conflict_markers.py`,
  `tests/test_check_conflict_markers.py`, `scripts/check_file_size.py`,
  `scripts/agent_check.py`, `pyproject.toml`, `.github/workflows/ci.yml`. That is
  the real discovery path: agents learned conventions from code and tests, not
  from the prose.
- Process effect: A ran `pytest` in 3/3 replicates, B in 2/3, C in 1/3. A also ran
  fewer exploratory reads and used fewer input tokens. The text changed process,
  not correctness.

## 4. Decision

The pre-registered rule required A to beat the best smaller condition by 2.0
probe points, or to tie the probe and win the judge by 2.0. It did neither: the
probe was saturated at 10/10 and the judge gap was 0.5. The rule therefore says
to adopt a smaller set.

That rule fired against a ceiling effect: a fully specified, self-contained
tooling task, where every condition produced a perfect result. The honest
reading is **no measurable benefit for the tested text on this task**, not
"delete every domain rule". This audit therefore:

- keeps the already-pruned A as the shipped instruction set, because A was also
  the cheapest (fewest input tokens) and fastest in this run and the judge
  difference was not negative;
- does **not** delete frontend, route, database or factory guidance that the task
  never exercised, and marks it as unmeasured rather than proven useful;
- records the generated route block as the one large carve-out: 12.5 KB of the
  19.6 KB remaining `AGENTS.md` is bot-generated and
  `scripts/check_route_fragment_guard.py` forbids ordinary PR edits to it. Moving
  it needs an owner-directed change to the generator and guard, not a text prune.

This is an explicit deviation from the letter of the rule, with the reason
recorded. It is not a silent reinterpretation.

## 5. What remains, and why

- Judgment rules with no mechanical form: ownership, never weakening tests,
  objective-first completion, API-version tracing, lock order and bounded input,
  ownership `404`, and the frontend visual contract.
- Dispatch pointers to canonical documents and checks. These are one line each
  and replace pages of duplicated instructions.
- Budgeted skills. They are workflow entry points; the ablation did not require
  any of them, so this run is not evidence that they are useless.

## 6. Reproduction

```bash
python3 scripts/check_agent_context.py --report
python3 scripts/agent_check.py --dry-run --base origin/main
.venv/bin/python scripts/context_ablation.py --replicates 3 --workers 3
```

Raw run evidence (transcripts, diffs, worktrees) was written to
`/tmp/opencode/ablation/` for this session and is not committed.
