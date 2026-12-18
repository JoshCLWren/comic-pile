# Issue #6793 Roll landing-sequence evidence (post-#6860)

**Status:** Fix awaits CI at this head. Production acceptance remains open.

This note records what was verified locally at the merged head (`bbc5875c4df702c07691309043c4597206ad4347`, which includes PR #6860, the first slice of this issue) and what remains outstanding. It is not a claim of deployed production acceptance.

## What #6860 delivered (merged)

- Authoritative landing playback on RollPage: the typed face plan (#6791) is snapshotted at command time, the landing sequence from the offer response is played step by step (Roll Again announces on the existing lower-third, repeated action faces repeat), and the exact winning comic is revealed on Rate only after the sequence settles.
- Frozen-snapshot resolver with fail-safe identity matching (`frontend/src/pages/RollPage/rollSpin.ts`): the numeric face never settles a face whose comic matches neither supplied identifier; stale/changed compositions fail safe instead of retargeting.
- Chromium actual-path spec `frontend/src/test/issue-6793-roll-landings.spec.ts`, inventoried as ROLL-022 (P1) in `docs/e2e-behavior-inventory/roll.yaml`.

## Local verification at this head

Unit (all green, `frontend/`, Node 24, pnpm 10.15.0):

```sh
pnpm exec vitest run src/unit/rollSpin.test.ts src/unit/rollFacePlan.test.ts \
  src/unit/useRollActions.spin.test.tsx src/unit/useRollCommittedPool.test.tsx \
  src/unit/useRollActions.snooze.test.tsx src/unit/useRollActions.poolRefresh.test.tsx \
  src/unit/rollAgainScopedRefresh.test.tsx src/unit/useRollDieMedia.test.tsx \
  src/unit/useRollPendingSync.test.tsx
# Test Files 9 passed, Tests 68 passed

pnpm exec vitest run src/unit/RollPage.committed-roll-again.test.tsx \
  src/unit/RollPage.committed-pool.test.tsx src/unit/RollPage.committed-pool-transitions.test.tsx \
  src/unit/RollPage.test.tsx src/unit/ThreadPoolEligibleMappings.test.tsx \
  src/unit/ThreadPool.scroll.test.tsx src/unit/DecisionCard.test.tsx \
  src/unit/useRollRating.request-scopes.test.tsx src/unit/RollDiceButton.caption.test.tsx \
  src/unit/RollPage.committed-roll-again.test.tsx
# Test Files 9 passed, Tests 87 passed
```

Chromium spec (built bundle served statically; every `/api/**` call is intercepted by Playwright fixtures, so no owner data or production backend is involved):

```sh
pnpm run build
python3 scripts/e2e_native_ingress.py &   # serves static/react on 127.0.0.1:9000
cd frontend
E2E_REGRESSION_SELECTION=$PWD/test-results/regression/selection.json CI=1 \
  pnpm exec playwright test --config=playwright.regression.config.ts \
  issue-6793-roll-landings.spec.ts --workers=1
# 8 passed
```

Covered by the spec: d20 with 16/10/2/20 comics (16 and 10 under the tag filter), repeated Roll Again landings announced per face, Rate handoff with the exact winning cover, no intermediate rating surface, exactly one `POST /api/v2/roll/offer`, no snooze/die writes, no blank atlas faces, empty-filter restoration, single-comic direct read, typed Deep Cut handoff (final comic, not the action face), and a stale-identity fail-safe with recovery on re-roll.

The ROLL-022 selection is present in the `p1-p2` regression selection (`node frontend/scripts/e2e-regression.mjs --scope p1-p2 --list`), so the scheduled Chromium regression lane runs this spec.

## Real-backend authenticated Roll Again (added after #7050)

`frontend/src/test/issue-6793-authenticated-roll-again.spec.ts` (ROLL-022) now drives the same behavior against the real native API and a disposable PostgreSQL test database instead of Playwright-intercepted fixtures: a fresh authenticated user with two series on a d6 receives the typed plan `comic, comic, deep_cut, roll_again x3`, rolls through the real die until an offer commands a Roll Again landing, and asserts the lower-third announcement was painted for that exact face, the die stayed guarded, the activation issued exactly one `POST /api/v2/roll/offer` and no other Roll write, and Rate revealed the exact comic the offer named (settled-face identity matches the payload). This spec has not been run at this head; CI is the gate.

## Not recorded — remains outstanding

- **Deployed authenticated Roll Again evidence on the production deployment is not recorded here.** It cannot be produced from this environment: no production credentials are available to this factory run, and mutating the owner's production library to perform a roll is out of scope. This remains the open acceptance item for #6793. It must be recorded from an authorized authenticated session on the deployed app (record only the redacted offer count, commanded sequence, settled face and revealed comic, never credentials or raw payloads), and #6793 must stay open until that evidence is attached.
- No claim is made that Deep Cut or Finish Him are shipped or ranked here; those are populated by later issues.

## Scope note

The changes in this branch are: this evidence record, the roll.yaml inventory entry for ROLL-022, the docs/README.md link entry, the api.test.ts fix for the BugReportApi.create call, the new authenticated Roll Again Chromium spec `frontend/src/test/issue-6793-authenticated-roll-again.spec.ts`, and the native ComicVine v2 HTTP test files `native/roll-service/tests/comicvine_v2_http.rs` and `native/roll-service/tests/comicvine_v2_http/series_import_graph.rs`.
