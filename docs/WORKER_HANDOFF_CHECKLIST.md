# Fresh-worker start-to-handoff checklist

This page is for a worker that has just received a Comic Pile issue or pull
request: a new clone, a GitHub connector, no conversation history, and possibly
no local factory tooling. It is deliberately self-contained. Everything required
is in this repository; a Rotisserie checkout or a local harness skill is never
required reading. Deeper Comic-local sources are linked where they already
exist.

## 1. Start: identity, claim path, and rereads

Choose a claim path explicitly and record which one you used in your first
comment or handoff.

**Controller reservation path (when the controller claimed the work for you).**
The issue or PR already carries `factory`, one stage label, and one owner label
(for example `factory:local`). Before editing, verify the accepted claim on the
live issue: it exists, it names you or your lane, and it has not expired. A local
`factory:local` claim expires after 60 minutes without GitHub-recorded activity;
a numbered worker claim has a 15-minute TTL when no workflow run is active. Read
the claim comment or receipt, not just the label. Do not edit if the claim is not
live or belongs to another owner.

**Label-only path (no controller claim available).** Claim the issue yourself
with a unique per-worker label such as `agent:<worker>-<issue>`
(`agent:subq-savant-1.4-free-7568`), never a shared login identity alone. A label
is advisory: it keeps the item out of scheduling, but it is **not** a store lease
and does not prove that no other worker holds the work.

Before editing **and again before pushing**, reread live state: issue/PR labels,
claimed-by, current head SHA, and any open PRs or reviews for the same issue.

If any of that conflicts, the head moved, or the state cannot be read: **STOP**.
Record the state as `unknown` (never assume it is free), do not overwrite another
worker's branch, labels, or claim, and hand off with the exact blocker and next
owner.

## 2. Labels and provenance at publication

At publication the metadata must describe the work that actually happened.
[The mandatory label state machine](AUTONOMOUS_FACTORY_POLICY.md#mandatory-label-state-machine)
and [factory GitHub visibility](FACTORY_GITHUB_VISIBILITY.md) are the canonical
details.

- Keep `factory` plus exactly one workflow stage: `factory:building`,
  `factory:review`, `factory:changes-requested`, `factory:ci`, `factory:ready`,
  or `factory:blocked`.
- Keep exactly one next-action owner: `factory:local`, a `factory:<worker>`
  label, or `factory:unowned`.
- The `via:*` provenance label must name the lane and model that produced the
  current head (for example `via:local/subq-savant-1.4-free`).
- The head commit's `Model:` trailer must name the same model.

If the label, the trailer, and the actual work disagree, do not publish the PR as
verified. Correct the metadata, or hand off and say exactly what is wrong.

## 3. Issue linkage (standalone first line)

- `Closes #N` (also `Fixes #N`, `Resolves #N`) **only** when merging the PR fully
  satisfies the issue.
  - Correct: `Closes #7568`
  - Incorrect: `Closes #7568` on a PR that delivers only part of the acceptance
    criteria.
- `Part of #N` for partial delivery. It never closes the issue at merge.
  - Correct: `Part of #7532.`
  - Incorrect: `Part of #7532, following the plan in the comment below.`
    (the linkage is buried in prose instead of standing alone)

Put the line on its own, as the first line of the PR body. Never standalone-close
a partial delivery.

## 4. Visual/UI evidence

This applies whenever the PR changes what a user sees. Follow
[the frontend visual grammar](FRONTEND_VISUAL_GRAMMAR.md) as well.

The Rendered UI Audit runs nightly, not on pull requests, so run your own audit
file locally. It runs every `frontend/src/test/**/*.audit.ts` at
**390px and 1440px**, with **2s of injected latency on `POST /api/v2/roll/offer`**
(each audit test delays that route, then falls through to the real response).
Each UI issue adds its own `frontend/src/test/roll-issue-<N>.audit.ts`; the
browser test is the acceptance. **Missing video never blocks**, and a video test
in the diff is not a substitute for a passing recorded audit run.

Non-visual PRs need no video. Say explicitly that there is no visual change
instead of attaching unrelated footage.

## 5. States, never blurred

- **published**: the branch is pushed and the PR is open. CI may still be
  pending.
- **waiting-for-evidence**: required checks, approvals, or recordings are still
  outstanding.
- **verified**: exact-head approval, every required gate, and complete evidence
  at that head.

CI green alone is never `verified` for visual work.

## 6. Handoff receipt

Every handoff ends with:

- **Status**: one of the states above.
- **Blocker**: exact (check name, missing artifact, conflicting owner, unknown
  state).
- **Next owner**: account or lane.

"Done" without an exact blocker and next owner is incomplete. An unreadable
store or ownership state is recorded as `unknown`, never as free.

## Optional background from the upstream factory

These summaries are operational, not required reading. The upstream issues are
optional background only; nothing in this section needs to be opened.

- **Rotisserie #735 (handoff enforceability).** The controller-backed claim is
  the enforced ownership path; a manual `agent:*` hold is advisory and does not
  prove the store lease is clear. A claim receipt identifies the GitHub login,
  not a distinct worker, so workers sharing a login stay distinguishable only by
  a unique per-worker label. Publish only after ownership, verification and
  evidence are provable. Optional background:
  [rotisserie#735](https://github.com/JoshCLWren/rotisserie/issues/735).
- **Rotisserie #730 (evidence gate).** For an `evidence:video` issue, a PR needs
  a recorded video for each viewport the issue lists in its `Evidence:` line
  (for example `Evidence: 390px, 1440px; latency roll/offer=2000ms`), and the
  reviewer watches it against the reported symptom before approving. Test code
  alone does not satisfy the gate. Optional background:
  [rotisserie#730](https://github.com/JoshCLWren/rotisserie/issues/730).

## Comic-local sources

- [Issue execution protocol](ISSUE_EXECUTION_PROTOCOL.md)
- [Autonomous factory policy](AUTONOMOUS_FACTORY_POLICY.md)
- [Factory GitHub visibility](FACTORY_GITHUB_VISIBILITY.md)
- [Frontend visual grammar](FRONTEND_VISUAL_GRAMMAR.md)
- [Product acceptance protocol](PRODUCT_ACCEPTANCE_PROTOCOL.md)
