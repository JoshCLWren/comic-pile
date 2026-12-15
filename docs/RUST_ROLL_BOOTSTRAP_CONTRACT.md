# GET /api/v2/roll/bootstrap: retired

`GET /api/v2/roll/bootstrap` and the session-initializing
`POST /api/v2/readingSessions` were deleted by #4299 after #4350 moved every
Roll page caller off them. Neither operation is registered in the native Rust
router, the Vercel ingress, the OpenAPI contract or the route census. An
unauthenticated probe of either one returns the Rust JSON 404
(`{"detail":"Not Found"}`), not a 401.

## What replaced it

The Roll page reads bounded, owner-scoped resources instead of one
whole-library payload:

- `GET /api/v2/roll/die-state`: the current logical die, the d2-d20 ladder and
  the last recorded roll.
- `GET /api/v2/roll/eligible-issue-ids`: the ordered eligible issue and thread
  identifiers for that die, with browser snoozes applied, plus `pool_reason`
  and `graph_status`.
- `POST /api/v2/issues/cards`: card details for the visible faces only.

Pending selection is browser-owned (#4350). Blocked-roll recovery guidance is
built on the client from the canonical dependency resources. The server keeps
one bounded recovery builder (`native/roll-service/src/roll_recovery.rs`) only
for the 409 detail of `POST /api/v2/roll/switch-prerequisite`.

A Roll write that needs a reading session initializes one itself
(`reading_session_write::resolve_or_initialize`, #6497), so no client calls a
session-initialization endpoint.

## Guards

These checks fail if either operation is registered again:

- `native/roll-service/src/openapi.rs`:
  `retired_bootstrap_and_session_initialization_stay_unpublished`.
- `native/roll-service/tests/service.rs`: the unauthenticated 404 probes.
- `api/native_api.rs`:
  `retired_roll_bootstrap_and_session_initialization_return_json_404`.
- the owning per-family route fragments' `v1_dispositions` (derived at check
  time): the retirement cross-reference for the GET, checked by
  `node scripts/generate_live_route_census.mjs --check`. The POST path is
  simply unregistered and returns the Rust JSON 404.

#5886 then retired the `GET /api/v2/readingSessions` List/Get/details/snapshots
reads (and the POST tombstone that pinned its 404) and the session page, so no
read-only session route remains; #3230 moved the issue-create undo restore to
the sessionless `POST /api/v2/undo/snapshots/{snapshot_id}/restore`. The legacy
session path remains mounted only until #5886 deletes it with the session-only
tables.

`native/contracts/roll-bootstrap-v1.openapi.json` and `tests/fixtures/roll-v2/`
are frozen historical material from the retired Python oracle. Nothing serves
or regenerates them.
