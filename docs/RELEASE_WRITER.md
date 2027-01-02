# Release Writer: direct Neon publication

## Post-incident status

**Reactivated after the October 20, 2026 incident**, with automatic execution
limited to exactly one merged pull request per release-writer run. The previous
unbounded historical reconciliation and hourly scans remain removed. The writer
publishes straight to Neon without invoking the ComicPile Vercel API. PR #3989
stopped the original workflow; PR #3991 installed the isolated direct-Neon
publisher.

## Workflow

Release writing is internal GitHub Actions automation, not a user-facing API client.
A trusted `pull_request_target` closed event processes only merged PRs using
`main` code. Manual dispatch requires an exact merged PR number. Factory merges
performed with `GITHUB_TOKEN` do not emit `pull_request_target`, so the writer
also reacts to `Factory Ready Merge Drain` and `Fixed Model Factory Dispatcher`
`workflow_run` completions by dispatching exact-PR release-writer runs for
recently merged PRs (bounded lookback, not a historical reconciliation).

Recovery after a missed event, a failed generation, or a failed persistence step
is driven by `Deploy Production` completions and a bounded six-hour sweep rather
than by an unbounded schedule. The trusted `recover` job uses the single
deployed-revision verdict
(`deployed_revision_verdict` in `scripts/deployed_revision.py`): the Vercel
production-alias API is deployment truth, the live `/api/v2/health` build
identity is content truth, and repository HEAD is never deployment evidence
(it is only a trigger input). Recovery keeps only merged PRs contained in
**both** the alias revision and the content revision, and selects the oldest
one with no release-ledger row. It dispatches exactly one `workflow_dispatch`
run for that PR, so a failed or missed writer event is retried on the next
successful deployment without manual refresh and without announcing
undeployed work. In an alias-ahead-of-content window deploy verification
passes on alias truth while recovery waits for the serving content to catch
up; in an alias-behind-content window recovery waits for the alias. The
bounded publication delay is therefore **one successful production deployment
plus one complete writer run**; a failed write is retried by the next deployment.

Recovery is serialized and reads the ledger at most once per deployed revision
(#7623). One read-only connection answers both the oldest-missing selection and
the coverage proof; a recovery that proved every deployed source covered leaves
a cache watermark keyed by the deployed revision, so repeated deploy events,
reruns and the six-hour sweep for the same revision skip the connection
entirely. A recovery that dispatched a writer leaves no watermark, so the next
run still confirms the publication. Overlapping recoveries share one
concurrency group with `cancel-in-progress`, so a newer event replaces a stale
queued or running duplicate instead of adding another ledger read.

Each PR gets its own release-writer concurrency group so a later merge cannot
replace an earlier pending PR. Single-writer publication is preserved by the
trusted Neon publish transaction: source identity rows are locked/checked and
inserted with `ON CONFLICT DO NOTHING`, so duplicate dispatches are idempotent.
The recovery selector reuses the same two ledger source identities and fails
closed on ambiguous provenance; repeated discovery never duplicates or rewrites
a correct entry.

1. An unprivileged generate job invokes the restricted OpenCode agent. The
   release_writer.py helper validates content and classification and writes
   one local JSON candidate. No Neon credential or Vercel release token is
   supplied to the agent.
2. The candidate is transferred between jobs as a short-lived GitHub Actions
   artifact containing release content and public merge metadata only.
3. A separate trusted persist job rechecks the PR number and merge SHA against
   GitHub, re-proves via the same `deployed_revision_verdict` that the merge is
   still contained in both the live alias revision and the serving content
   revision before loading any database credential, reclassifies a complete
   test-only diff as internal, validates public/internal provenance and
   reader-facing content again, and connects directly to production Neon
   PostgreSQL using a DSN obtained through the Neon management API.
4. Parameterized SQL inserts a record only when both stable source identities
   are unused. Exact retries are no-ops; conflicting PR or SHA identities
   fail without overwriting records (even retracted ones).
   `scripts/release_ledger_publish.py` does this write. It runs the overlay
   publisher for validation and stores provenance in `release_provenance` and
   its child tables, not in `releases.provenance_json`.

No Vercel invocation or ComicPile HTTP API is needed to check/write releases.
The public What's New read API continues to read the releases table.

## Typed provenance (#7645)

`releases.provenance_json` is normalized into a 1:1 `release_provenance` row
plus child tables (`release_inspected_issue_numbers`, `release_scope_fences`,
`release_contradicting_evidence`, `release_linked_issues`,
`release_changed_files`, `release_internal_terms`). The Rust release API reads
provenance only from the typed tables and, in the same transaction, still
writes the legacy JSON column (dual write), so rolling the application back is
safe. The additive migration backfills in one set-based pass, is idempotent on
re-run, and raises instead of silently losing an object it cannot represent.

The direct-Neon publisher used by this workflow is installed from the
Rotisserie factory runtime, not this repository. It inserts into `releases`
and sets only `provenance_json`. The `trg_releases_project_provenance` trigger
copies each inserted or changed object into the typed tables, so a release
from any writer reads back with its provenance. An object that does not fit
the typed shape is stored as legacy JSON only. The trigger logs a WARNING and
clears the stale typed projection.
The legacy column and the dual write are removed by the drop issue
(#7656-7662), never by this step.

## Secrets and scope

The existing production migration configuration NEON_API_KEY (repository secret)
and NEON_PROJECT_ID (repository variable) is available only in the trusted
persistence job. The DSN is masked and never added to agent prompts, artifacts,
logs or the generate job. NVIDIA_API_KEY remains in the generation job.

The current integration uses the existing production neondb_owner connection.
Before reactivating, prefer replacing it with a dedicated release-table-only
Postgres role; the new code requires SELECT and INSERT on releases plus sequence
usage. No Neon branch, clone, migration or database mutation is involved here.

Legacy RELEASE_API_URL and RELEASE_WRITER_TOKEN are not configured in the new
production writer workflow. Their helper fallback remains only for older
unit tests and backwards compatibility, not the GitHub Actions path.

## Operating constraints

Do not restore the September 22 backfill, a schedule, or broad source
reconciliation. The merge-drain `workflow_run` recovery is a bounded lookback
(30 minutes, at most 20 PRs) that dispatches exact PR numbers; deployment-driven
recovery inspects at most 72 hours and three pages of merged PRs and stages at
most one source per run. Neither is a historical scan. Generation and trusted
persistence are separate jobs; the latter runs only after generation succeeds
and deployment is re-proven. The factory completion dispatcher remains disabled
to prevent duplicate releases from the same merged PR.

Exact source checks, content validation, conflict handling, idempotent retries,
and isolation of model and database credentials are required. A production
publish run must be inspected separately after activation to confirm runtime
health and the published source record.

Public releases must have reader-visible classification evidence and
honor linked-issue scope fences. Internal-only changes are recorded with
internal visibility. A staged candidate does not count as published:
only a successful trusted Neon transaction establishes durability.
