# GET /api/v2/roll/bootstrap: behavior contract

> **API v2 is a URL contract, not Rust.** The only public Roll bootstrap GET is
> `GET /api/v2/roll/bootstrap`, served by `api/native_api.rs` from the contract
> in `native/contracts/v2-runtime.openapi.json`. Python has no Roll bootstrap GET
> handler: the v1/legacy aliases and Python read model were removed during the
> cutover (#4397), and the frozen Python v2 projection/parity oracle was retired
> by #4738. #4350 remains open for complete caller migration. The `v1`
> directory in `tests/fixtures/roll-v2/v1/` is a
> golden-fixture revision, **not** the public API v1 route. Do not change the URL
> or treat one endpoint as the implementation of another.
>
> The current owner contract in #4335 retires Bootstrap after all real consumers
> move to scoped resources. #4350 owns caller migration and #4299 owns server
> deletion; both remain open. This document describes the current interim native
> v2 behavior. Older notes about a v1-to-v2 migration or component gates are
> historical, not active instructions.


The wire contract is the native operation `GET /api/v2/roll/bootstrap` and its
`BootstrapResponseV2` component. `frontend/src/generated/openapi.ts` is generated
from it; the generated client in `frontend/src/generated/nativeV2Client.ts` is
the typed caller surface over that payload, and the hand-maintained Roll pool
types in `frontend/src/types/rollPool.ts` carry the UI-side pool/recovery
shapes. Do not introduce a second schema or another field inventory.

The executable witnesses are the Rust unit tests in
`native/roll-service/src/bootstrap.rs` plus the native contract-generation check
described in `native/contracts/README.md`. JSON under
`tests/fixtures/roll-v2/v1/` is historical fixture material from the retired
Python oracle; nothing regenerates native output from it.

## Reproduce

All Rust database-backed bootstrap tests require `RUST_ROLL_TEST_DATABASE_URL`
and **fail** with setup instructions when it is unset; reporting success without
exercising SQL is forbidden. Point it at a disposable local PostgreSQL test
database. The `RUST_ROLL_ALLOW_DB_SKIP` override is deliberately unsupported and
rejected. Never point the suite at a reader's library, a read-only testuser
snapshot, or production.

```sh
RUST_ROLL_TEST_DATABASE_URL=postgresql://... \
  cargo test --manifest-path native/roll-service/Cargo.toml --locked bootstrap
```

The deployable field list is pinned by
`openapi::tests::bootstrap_and_reading_session_responses_keep_their_typed_ui_fields`
in `native/roll-service/src/openapi.rs`.

**Historical methodology.** This describes the retired Python oracle harness.
The fixtures under `tests/fixtures/roll-v2/v1/` are frozen history: no test
reads them and no Python bootstrap GET exists to regenerate them. Keep them for
the fixture-design record and use the Rust witnesses named above for live
verification.

The decision clock is 2026-01-04 12:00 UTC. Model session/snapshot defaults and
bandwidth initialization use that clock too; authentication used real short-lived
synthetic credentials generated in memory. No tokens are stored in JSON. Each
case seeded its own owner and library using database-generated keys. JSON mapped
those keys to ordinal identities per domain; ordering, nulls, numbers, labels,
fixed timestamps and all response fields remained significant. Repeated GETs
returned identical payloads and left the post-first-request state unchanged.
Changing an expectation once required an explicitly reviewed Python-contract
change and fresh isolated Python capture; that path no longer exists.

## Historical scenario matrix

The matrix below records the retired Python oracle's fixture design. It is not a
description of current GET side effects: the native GET is read-only, and explicit
session initialization now belongs to `POST /api/v2/readingSessions`.

All historical happy-path fixtures used the Reading List engine enabled with a local-only
approval reference. Unless specified, Alpha and Beta each had two unread issues,
queue positions 1 and 2, no mappings, and a recent existing d6 reading session with
uninitialized bandwidth. `before` and `after` captured reading-session fields,
issue read state, event count, full undo snapshot content, and live thread state.

| Fixture | Distinguishing setup / behavior |
| --- | --- |
| new_session | No prior session; creates session and session-start undo snapshot |
| existing_session | Reuses recent unended row; initializes bandwidth once |
| no_eligible | Empty library; empty candidates and summaries, stable repeat GET |
| pending | Beta #1 remains pending; active thread retained |
| snoozed / skipped | Alpha excluded via the respective session ID collection |
| manual_die | Manual d4 overrides automatic die selection |
| auto_die | Synthetic session rate event with die_after=8; automatic ladder evaluated by the bootstrap handler |
| last_read | Same session-scoped rating/read event projects Alpha #1 and read time |
| recovery | Strict Alpha #1 before pending Beta #1; structured blockers and readable prerequisite |
| strict | Alpha #1 before Beta #1 blocks Beta |
| loose | Same placements permit independent series frontiers |
| overlap | Strict placements plus confirmed per-thread volumes and approved Beta-over-Alpha overlap |
| timezone_valid | Whitespace-trimmed America/Chicago captured once |
| timezone_invalid | Invalid zone ignored; bootstrap succeeds with timezone unset |
| timezone_preserved | Existing Asia/Tokyo retained despite browser America/Chicago |
| auth_* | Missing/malformed/expired/refresh/revoked/deleted-user/missing-jti/password-change rejection; no reading writes or refresh rotation |

## Current request flow and side effects

> **Compatibility discrepancy:** [#4405](https://github.com/JoshCLWren/comic-pile/issues/4405)
> establishes sessionless Roll with browser-owned pending state. The native
> service still creates six-hour server sessions and stores pending selection in
> PostgreSQL. The flow below documents current implementation, not approval of
> that server-session boundary as the final product contract.

1. `get_current_user` verifies the signed access JWT, expiry, string subject/jti,
   access-token type, revocation, and credential epoch before reading history.
   Reading-history sessions are not login credentials.
2. `POST /api/v2/readingSessions` is the explicit initialization boundary. It
   creates or reuses the reader's active session and performs the required
   initialization writes. `GET /api/v2/roll/bootstrap` then reads that session in a
   read-only transaction and returns `404 No active session` when none exists.
3. Browser timezone is accepted by the initialization POST. The GET may carry the
   legacy query parameter, but it never persists timezone, infers bandwidth,
   creates a session, or writes an undo snapshot.
4. The GET loads die/ladder internally for selection, plus session mode, pending
   state, durable exclusions, canonical eligibility, recovery, issue identities,
   provider artwork URLs, reader stats, group routes, and session-scoped last-read.
   Die fields are not in the current Bootstrap response; clients read them from
   `GET /api/v2/roll/die-state`.
5. Canonical eligibility is loaded even when the rollout setting is off. The pool
   excludes this browser's temporary snoozes before taking the first `die`
   eligible series, replenishing in queue order (#6029).
6. The response projects `rollable`, nullable `last_read`, a single `pool_reason`,
   recovery blockers, tag rows, and the current session/pending state. Stored
   blocked/frontier flags are not the Roll authority.

The GET performs no writes: it does not initialize history, capture timezone,
rate/read an Issue, roll/select a target, change queue positions, rotate refresh
credentials, or emit a reading Event. The explicit POST owns initialization.

## Error boundary

Auth failure occurs before reading-history access. HTTP 422 validation remains in
the OpenAPI contract for request-shape errors; timezone is a string on the explicit
initialization POST. Dependency outages use the native service's stable 503
boundary; unforeseen failures use its 500 handler.

A reader-authored constraint cycle is contained to affected Threads. Healthy
Threads retain their candidates, while cyclic Threads report a `reading_cycle`
blocker. Converted/historical edges are not loaded and cannot create a cycle.
Existing auth, recovery, route-versioning, and Reading List engine tests remain authoritative.

### Historical campaign checklist

The remaining-work list formerly maintained here targeted the retired Python
oracle and pre-cutover campaign. It is preserved only as provenance. Current
witnesses are the Rust tests named at the start of this document; no Python/Rust
status matrix, SQL-budget program, or unused parallel route is a current exit gate.

## Production runtime proof (2026-11-07)

Authenticated production execution of `GET /api/v2/roll/bootstrap` in the
native Rust runtime was verified via a Playwright (MCP) browser session
against `https://comic-pile.vercel.app` on 2026-11-07 (UTC). This is historical
runtime evidence for that snapshot; it does not satisfy the reopened #4350
zero-Bootstrap-consumer acceptance.

Evidence captured in that session:

- Login as the production owner account via `/login` → `POST
  /api/v2/auth/login => 200`, then `GET /api/v2/auth/me => 200`.
- Roll page (`/`) rendered the `Roll` heading, die selector (`d20`
  pressed), account identity `Josh_Digital_Comics`, and "20 in play / 20
  mapped results" with all 20 die faces.
- Browser network ledger showed `POST /api/v2/readingSessions => 200`,
  `GET /api/v2/roll/bootstrap?timezone=America%2FChicago => 200` on
  initial load, and `GET /api/v2/roll/bootstrap => 200` plus `POST
  /api/v2/roll/offer => 200` after clicking "Roll the dice"
  (`#main-die-3d`).
- The rendered roll landed on "Rolled 14 of d20 · #14 in queue — Jenny
  Sparks: The Secret History of the Authority #1" with the rating slider
  (`3.0`, `d20 → d20`) visible, confirming session/pending/die/rollable
  selection over the live bootstrap payload.
- Response headers for the bootstrap GETs and the roll offer POST:
  `x-comicpile-api-runtime: rust`, `server: Vercel`,
  `content-type: application/json` — i.e. the native entrypoint named by the
  then-current `vercel.json` served successful authenticated production Roll
  traffic, not only route configuration. The entrypoint was later renamed to
  `api/native_api.rs` without changing this wire contract.
- A direct authenticated `fetch` with the browser's own token returned
  `200` and `x-comicpile-api-runtime: rust` with the `BootstrapResponseV2`
  top-level keys (`session_id`, `user_id`, `current_die`,
  `manual_die`, `pending_thread_id`, `last_rolled_result`,
  `session_mode`, `active_thread`, `roll_recovery`, `bandwidth`,
  `rollable`, `pool_reason`, …), `current_die: 20`, `session_id: 1018131`,
  `user_id: 25`, consistent with the rendered "20 in play" UI.

No credentials, tokens, or passwords are stored in this document. The
production password supplied for the check must be treated as rotated
after use and must never be committed (see `docs/api/PASSWORD_POLICY.md`).
Any follow-up cleanup (#4350) still requires green exact-head CI and
independent semantic/acceptance review; this proof does not by itself
authorize removing other Python operations.

### Residual #4369 surfaced (2026-11-07)

Audit of the #4369 losses against the current native v2 adapter found
tags, `pool_reason`, `roll_recovery` + bandwidth/session mode,
session/pending, die, and rollable issue/routes already carried, with
adapter and contract coverage. Two residuals remain:

- Excluded/inactive/blocked/stale counters (`inactive_count`,
  `excluded_count`, …) are not carried by v2. The current adapter
  explicitly retires them and the v2 fixture asserts their absence;
  v2 replaces that whole-library report with the single
  `pool_reason` explanation, and no live frontend surface consumes
  the retired counters. This retirement is intentional and must be
  reconciled with `AGENTS.md` wording before claiming the counters
  are "preserved".
- `overflow_routes_count` was sent by native Rust but dropped by
  `adaptRollV2Bootstrap`, so a "+N more" route overflow was invisible
  even though the v2 type capped routes at 3. Fixed by carrying the
  validated count through `RollBootstrapThread.overflow_routes_count`
  and rendering "+N more" in `ThreadPool`'s existing continuity line
  (semantic `--theme-continuity-accent` role, no new visual value),
  with adapter/unit coverage for the carried count and fail-closed
  rejection of negative or missing counts.

## Scoped-resource migration status

Bootstrap remains the source for session/pending/recovery, last-read, and the
current Roll row metadata. The scoped resources are partially mounted:

- `GET /api/v2/roll/die-state` is authoritative for the selected die, ladder,
  readout, die size, and 3D model. Bootstrap no longer carries die fields.
- `GET /api/v2/roll/eligible-issue-ids` supplies ordered eligible IDs and the
  browser snooze cookie, but `RollPage` still derives its row source from
  `bootstrap.roll_pool`.
- `POST /api/v2/issues/cards` enriches the visible eligible batch, with Bootstrap
  metadata retained as fallback.

A cold Roll load currently uses one session POST, one Bootstrap GET, one die-state
GET, one eligible-IDs GET, and one bounded issue-cards POST. The composed
`useRollResourceSnapshot` remains unwired.

Do not retire Bootstrap while any real consumer still depends on it. #4350 owns
complete caller migration (including pending, rating, reset, recovery, last-read,
and snooze paths) and #4299 owns server deletion after zero-consumer evidence,
exact-head CI, and independent review. `last_rolled_result` remains session-scoped
in Bootstrap; the scoped global `last_roll` must not hydrate a stale pending state.
