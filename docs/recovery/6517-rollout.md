# ComicVine recovery rollout (#6517)

This is a manual recovery. Keep the failed factory attempt and existing hold
separate from review of the two recovery PRs. Do not modify historical migrations
or discard legacy identity evidence.

Before deploying, verify Neon point-in-time recovery and capture the current
production baseline. Leave the advisory lock enabled; a pending owner write
may delay the migration, and a lock timeout requires a retry. V17 can exceed
the old 30-second statement limit on a populated collection; the deploy runner
uses a bounded 180-second session limit without changing the database default.
Use isolated PostgreSQL fixtures for rehearsal. Get owner approval before
creating any hosted database copy, and remove any approved test resource after
use. Never rehearse against the production connection. Capture issue IDs, statuses,
read timestamps, ratings/history, and unread CBL entries and relative positions.

- V18 fills missing catalog parents from unambiguous cached provider metadata.
  It does not overwrite existing parents or resolve conflicts automatically.
  Conflicts with a deleted winner remain in the raw ledger, not in an
  unrelated mapping’s count simply because both have the same edition label.
- V19 is all-or-nothing for the reviewed collection. It binds 178 distinct local
  issues to verified provider issue and volume IDs. A missing or drifted row
  stops V19, and the deployment workflow will not promote that revision. Check
  the first unmatched issue or publishing run against the manifest before retrying.
  All six series must bind, including the 1999 Authority run verified by
  provider volume 7499 even if its thread title changed.
- V20 expects 100 publishing-series moves and 95 specific exact duplicates
  retained, not a blanket permission to skip occupied slots. The preflight
  checks each issue. A repeat requires the exact destination and canonical
  provider association for each previously moved issue. Any newly occupied
  slot, unread duplicate, or conflicting canonical destination aborts the
  transaction. Preserve the per-issue dispositions from the rehearsal before the
  transaction ends; the temporary table is not an audit log.
- V21 removes only the disproven Whittier Legacy association, retaining rejected
  evidence and both reading records. Do not use a collected edition as an exact
  replacement for the standalone story.

After deploy, inspect the new production revision and migration history. Recheck
the 178 exact identities and parents, all 195 move dispositions, the Whittier
records, and the preserved history, ratings and unread CBL positions against
the baseline. Report exceptions explicitly. CI or a green health endpoint
is not evidence that production records were corrected.
