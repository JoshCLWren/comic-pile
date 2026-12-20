---
name: github-issue-kanban
description: Use GitHub Issues as the Comic Pile kanban and execution queue. Trigger whenever the user asks an agent to do the next task, pick the next issue, work from the backlog, update issue status, plan issue work, or keep GitHub work synchronized. Use this skill before editing code for any issue-driven task in this repository.
---

# GitHub issue workflow

Use GitHub Issues as the only backlog and status source of truth. Do not maintain a parallel Markdown kanban. Local plan files are implementation references for large issues, not a second status system.

## Select work

Inspect the open issue queue, live claims, dependencies, and existing PR completion work with the GitHub CLI/API. Apply the selection priority in `docs/AUTONOMOUS_FACTORY_POLICY.md`. This checkout has no `make next-task` or `make start-task` target. Use the issue explicitly assigned by the user or selected by that policy. Epics, PRDs, manual-only issues, blocked work, live-claimed work, and unresolved dependencies are not ordinary autonomous candidates.

Then read the selected issue body, the files it names, `AGENTS.md`, and
`docs/ISSUE_EXECUTION_PROTOCOL.md`. For factory work, also read
[docs/AUTONOMOUS_FACTORY_POLICY.md](../../../docs/AUTONOMOUS_FACTORY_POLICY.md) and the latest canonical handoff note. Do not load unrelated
comment history. If the issue points to `docs/issue-plans/<number>.md`, read that plan in bounded
chunks.

## Start work

Before editing code:

1. Confirm the issue is open and still eligible.
2. Confirm dependencies are closed or explicitly non-blocking.
3. Move the issue to active work. For factory work, replace the complete label set in one call.
   The set contains `factory`, `factory:building`, and exactly one owner label.
   One call makes sure that no reader sees a contradictory state between calls:

   ```bash
   gh api --method PUT repos/JoshCLWren/comic-pile/issues/ISSUE/labels \
     --input /path/to/complete-truthful-label-set.json
   gh issue comment ISSUE --body "Starting implementation from the repository issue workflow."
   ```

   Build the JSON label set from two parts. Keep the current labels that are not status labels.
   Add the target Ralph status, factory stage, and factory owner.
   Do not use add-only or sequential label calls.

4. Make the smallest complete change within the issue scope.
5. If required work is outside the issue, **do not create a new issue or split the parent**. Record the specific blocker or the needed follow-up in the canonical resume comment of the existing issue. Then ask the owner or the interactive coordinator for an explicit scope decision. Only an interactive session that the owner directs may authorize a child ticket during the Rust cutover. Do not create speculative bug, CI, test, or feature tickets only to clear the current task.

Issue work produces a pull request. After local verification, commit the implementation, push the branch, and open a ready-for-review PR linked to the issue. Do not leave completed issue work only in the local working tree. Use a draft PR only when the user explicitly requests one.

After you push, follow the **CI completion after every push**
section in [local-factory-session](https://github.com/JoshCLWren/rotisserie/blob/main/factory/.agents/skills/local-factory-session/SKILL.md).
Watch the current head commit through required CI. Repair failures locally, and report the actual result. A PR link with "CI pending" is not an ordinary completion boundary.

Continue authorized local factory delivery through actual independent review, the checked merge, deployment and real acceptance. Do not wait for scheduled review when an eligible local reviewer can run. In that case, follow
[the Codex Crouton adapter](https://github.com/JoshCLWren/rotisserie/blob/main/factory/.agents/skills/crouton-factory-codex/SKILL.md) and
[the executable ACP review path](https://github.com/JoshCLWren/rotisserie/blob/main/factory/docs/LOCAL_FACTORY_REVIEW.md).

Record the actual independent reviewer/model/session and current commit. Manually
use the canonical `factory:review` + `factory:local` claim only during active
local review, then clear it. Never invent a controller approval. Read only
ACP checkpoints/model-selection metadata and final reports/verdicts, not logs.
Preserve CI, independence, ownership, and the checks required before merge and production authorization.

For any Python tooling change, local verification must include the exact CI pair
`ruff check .` **and** `ty check --error-on-warning` against the whole repo, plus
`bash scripts/lint.sh` and the focused tooling tests. Path-filtered ruff or ty is
not a valid CI substitute. Ruff-only or pytest-only is not enough: CI fails the
required type-check job on ty warnings. One example is `redundant-cast`.
Do not recast a value after `isinstance` narrows it.

## Keep status synchronized

Use these labels:

| State | Label |
| --- | --- |
| Ready to implement | `ralph-status:pending` |
| Actively editing | `ralph-status:in-progress` |
| Code complete and checks running/passed | `ralph-status:in-review` |
| Cannot proceed | `ralph-status:blocked` |
| Completed | `ralph-status:done` |

When the work is blocked, leave the issue open. In one call, replace the complete truthful label set with `ralph-status:blocked` and the correct factory state and owner. Add a comment with the exact blocker and the decision that you need.

Preserve a handoff note. Clear active ownership when that is correct. Then go back to selection for the next executable item under the autonomous policy. Do not leave an active claim stranded.

When implementation is complete, run all required checks locally. Then move to review:

```bash
gh api --method PUT repos/JoshCLWren/comic-pile/issues/ISSUE/labels \
  --input /path/to/complete-truthful-review-label-set.json
gh issue comment ISSUE --body-file /path/to/verification-comment.md
```

Build the replacement label set from the issue's current unrelated labels plus the complete target Ralph status, factory stage, and owner. Never transition labels with sequential remove/add calls. The verification comment must include changed files, acceptance-criteria evidence, commands and results, and only owner-authorized follow-up issue numbers.

After the PR merges and acceptance criteria and issue closure are verified:

```bash
gh api --method PUT repos/JoshCLWren/comic-pile/issues/ISSUE/labels \
  --input /path/to/complete-done-label-set.json
gh issue close ISSUE --reason completed
```

If claimed work remains unfinished when you clear ownership, switch work, reach a runtime
limit, or end the turn, create or update one `<!-- factory-resume:v1 -->` comment in place. Keep
it compact: current head, hypothesis, files touched, passed/failed checks, next narrow verification,
remaining action, worker ID, and UTC timestamp. A takeover worker must verify the recorded head and
discard or update stale claims before it acts.

## Issue hierarchy

Use GitHub issue links for hierarchy:

- Epic: a broad outcome. Never select an epic as the next coding task.
- Task: independently executable implementation unit.
- Subtask: narrow prerequisite linked to its parent task.

Put `Part of #NUMBER` and `Depends on #NUMBER` in issue bodies. Add `epic`, `ralph-task`, or `ralph-subtask` labels so the selector can distinguish planning work from executable work.

## Rules for cheaper agents

- Do not dump issue comment history into context.
- Update the status label of an issue before you begin work on it.
- Do not close an issue without a verification comment.
- Do not skip tests or use CI as a debugger.
- Do not push Python changes after only path-filtered `ruff` or pytest. Run `ruff check .` and `ty check --error-on-warning`. Warnings from ty fail CI. Path-filtered ruff or ty is not a valid CI substitute.
- If the issue is too large for one run, preserve the remaining scope in the existing issue or PR handoff. Do not split it or create linked tasks/subtasks without explicit owner authorization for that exact creation.
