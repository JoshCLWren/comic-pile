# ComicVine recovery rollout (#6517)

This is a manual recovery. Keep the failed factory attempt and existing hold
separate from review of the two recovery PRs. Do not modify historical migrations
or discard legacy identity evidence.

Before deploying, verify Neon point-in-time recovery and capture the current
production baseline. Rehearse the exact migration stack against a disposable
copy, not against the production connection. Capture issue IDs, statuses,
read timestamps, ratings/history, and unread CBL entries and relative positions.

- V19 is all-or-nothing for the reviewed collection. It binds 178 distinct local
  issues to verified provider issue and volume IDs. A missing or drifted row
  stops V19, and the deployment workflow will not promote that revision. Check
  the first unmatched issue against the reviewed manifest before retrying.
- V20 expects 100 publishing-series moves and 95 specific exact duplicates
  retained, not a blanket permission to skip occupied slots. The preflight
  checks each issue. A repeat requires the exact destination and canonical
  provider association for each previously moved issue. Any newly occupied
  slot, missing evidence, or missing destination aborts the transaction.
- V21 removes only the disproven Whittier Legacy association, retaining rejected
  evidence and both reading records. Do not use a collected edition as an exact
  replacement for the standalone story.

After deploy, inspect the new production revision and migration history. Recheck
the 178 exact identities and parents, all 195 move dispositions, the Whittier
records, and the preserved history, ratings and unread CBL positions against
the baseline. Report exceptions explicitly. CI or a green health endpoint
is not evidence that production records were corrected.
