# Local factory independent review

Local and manual independent reviews follow the same review, approval, CI, and
automerge policy as remote reviews. They are a first-class review source when
the owner enables them, and the owner can turn local/manual review on or off.
A local review is not a separate ceremonial process and does not create a
permanent substitute for autonomous delivery.

The maintained launcher and instructions ship with the
[Codex Crouton adapter](../.agents/skills/crouton-factory-codex/SKILL.md). The
repository command `node scripts/local-factory-acp-review.mjs` invokes that
implementation; installed skills include the same launcher and reference.

## Local review contract

- The reviewer must be independent under the best-effort last-maker/last-repair
  rule: compare the reviewer's model/provider pair with the pair that authored
  the PR head or last repair. Unknown makes it acceptable; do not exclude all
  historical contributors.
- Review is source-only: inspect the exact current head diff, surrounding code,
  acceptance criteria, and tests; do not edit, rebase, merge, push, run tests,
  or poll CI. CI must be green before review and at merge.
- Approval uses the same forms as remote: a formal `APPROVED` review or an
  approval receipt/comment ending in `Verdict: approve`. `RotisserieOven` and
  `JoshCLWren` may approve each other; when the author account is the reviewer
  account, the factory seamlessly uses the alternate reviewer account.
- Approval is PR-level and durable across later pushes, rebases, main syncs,
  conflict repairs, and CI repairs until an explicit later rejection reopens
  review. Preserve existing review and approval evidence.
- Actionable findings remain blocking until resolved and independently accepted.
  A new push does not clear earlier findings.
- If the review would approve after a minor repair, rebase, or metadata/body
  correction, do not require another review round: with green CI and no
  unresolved findings, automerge immediately. A fresh independent review of an
  unchanged head is not automatically triggered.
- Review and repair assignments are counted as attempts for measurement; no new
  closure/re-age threshold is set here. Provider capacity failures are never
  charged to the PR or review process.

## Import actual local reviews

The owner can dispatch `factory-local-review.yml` on `main` with the `evidence`
JSON input. The workflow uses trusted main code and its own bot credential; PR
code never executes in this attestation job. The importer verifies the GitHub
run's actor, event, workflow path and branch, and records truthful local
reviewer identity in existing semantic/model/acceptance formats.

Do not submit secrets, raw transcripts, logs, or production data. Incomplete or
stale reports require fresh actual evidence. Clear completed local review claims
before submission. CI, implementation delivery, unresolved feedback,
dependency, main-health, and production required checks remain authoritative.
The importer clears the PR for canonical `factory:ci` reconciliation; the
normal approval/automerge path performs the merge.

The historical `alpha-acp` lane kind is a wire identifier, not a model
requirement. Record the actual confirmed model rather than inferring it from
the lane kind.

## Separate writer and reviewer identities

Adopters name both logins in `.rotisserie/config.toml`; they must differ:

```toml
[identities]
writer = "your-writer-account"
reviewer = "your-reviewer-account"
```

Invite the reviewer account as a collaborator with write access (formal reviews
need it), log it in once locally, and store its token as the
`FACTORY_REVIEWER_TOKEN` Actions secret (writer token:
`FACTORY_WRITER_TOKEN`). The reviewer token is injected per command only into
review jobs; implementation and repair jobs have it stripped and cannot post
as the reviewer. Tokens are never printed or logged. A configured reviewer with
no token fails closed. Credential separation is not model independence: the
last-maker/last-repair model/provider check decides who may review.

### Alternate reviewer account

An adopter may explicitly authorize its repository owner as the alternate in
the trusted main-branch `.rotisserie/config.toml`:

```toml
[identities]
alternate_reviewer = "your-repository-owner"
```

The same selector is used for recognizing and publishing approvals. `RotisserieOven`
and `JoshCLWren` can approve each other; when the primary reviewer opened the
PR, the factory uses the configured owner/alternate token to post the formal
approval without blocking. Environment-only alternate names are not
authorization.

## Green CI and automerge

Green required CI must exist before a review is assigned and when the PR is
merged; never review red CI. As soon as the PR is approved or a reviewer's
stated condition is satisfied with green CI and no unresolved blocking
findings, automerge immediately. Rebase and minor repairs must not hold a PR
open for redundant review or ceremony.
