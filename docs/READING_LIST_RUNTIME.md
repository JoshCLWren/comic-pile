# Reading List runtime

Reading Lists are the canonical owner-scoped record of reading order and live Roll
eligibility. They are implemented in native Rust and served under `/api/v2`; there
is no Python Reading List or custom-CBL runtime.

## Where the runtime lives

- `native/roll-service/src/reading_list.rs` owns list read/create/update/delete and
  the `GET /api/v2/reading-lists/{list_id}/reader` projection.
- `native/roll-service/src/custom_cbl.rs` owns the remaining authoring operations
  on `/api/v2/reading-lists`: issue search, export, overlap decisions, and
  adoption commits.
- `native/roll-service/src/reading_constraints.rs` validates the complete graph.
- `native/roll-service/src/reading_eligibility.rs` derives availability from that
  validated snapshot.
- `native/roll-service/src/option_inputs.rs` loads the owner-scoped inputs the
  evaluator consumes.

Authoring runs the shared graph validator inside the write transaction before
commit. Reader-authored (`origin=reader`) and unknown-historical (`origin=NULL`)
prerequisites have execution authority. Unknown historical prerequisites stay
enforced without fabricated reader origins; the official planner preflight
(reading-graph frontier audit) produces a fingerprinted receipt for remaining
unknown-provenance prerequisites. Converted rows remain audit data and are
excluded from both loading and cycle validation, so an inert legacy cycle cannot
veto a canonical Reading List write.

## Personal modes: deployment gate (#7227, #7228)

A shared definition seeds a new adoption. Existing personal mode, membership,
order, skips and gates are not rewritten by a template edit. No mode migration
or bulk conversion is required. Deploy the personal authority and authored
frontier together, never separately.

Before merging, use the exact candidate revision with an authorized **read-only**
production connection in `DATABASE_URL`. From the repository root:

```sh
cargo run --locked -p comicpile-roll-service --example personal_mode_preflight
```

The audit uses a repeatable-read, read-only transaction and rolls it back. It
lists mode differences and validates each affected owner's complete graph.
Keep the detailed JSON private. Record revision, UTC time, target, exit status,
counts and validation result in review. The last known comparison was three
personal strict / template loose pairs: list/definition 1000185/169,
1000186/170 and 1000187/171. Investigate missing, extra or changed pairs,
including an empty result. Stop on a failed audit or any invalid graph; do
not rewrite a list or weaken an explicit prerequisite to make it pass.

A green build or synthetic fixture is not this preflight. After deployment,
verify signed-in list and Roll behavior including the Black Hammer authored
#13 before #12, release dates and explicit prerequisites before issue closure.

## One eligibility answer

`reading_eligibility::evaluate` derives the first unread, non-collection-excluded
Issue in each active Thread. Strict authored order takes precedence over implicit
series numbering. Unconstrained Threads retain natural position and ID.
The snapshot validates the
complete authoritative constraint set before exposing candidates. A persisted
authoritative-prerequisite cycle is contained to its affected Threads: healthy Threads keep
their frontiers, while cyclic Threads report a `reading_cycle` blocker with the
exact Issues needed for repair.

The canonical surfaces consume this authority; per-surface activation is
described below. The Roll pool removes this browser's temporary snoozes before taking the first
`die` eligible series in queue order. Only genuine scarcity reduces its size (#6029). Collection exclusions use stable
Issue/Thread identities and normalized volume IDs, including ComicVine numeric and
`4050-` spellings; titles never infer identity.

## Release dates

Reader-entered exact on-sale dates (#6656) gate the canonical frontier with one
shared rule (`reading_constraints::is_future_release`). The snapshot computes a
deterministic as-of day as `now() AT TIME ZONE 'America/Chicago'` — the existing
owner/session timezone policy, never a UTC-midnight unlock — and carries it in
the snapshot's `release_context`. Queue, Roll, reading boundary, bootstrap, roll
offers/resources and the transaction loaders all read that same value, so every
candidate projection agrees without a second evaluator, a scheduled write, or a
provider lookup on the hot path. A known-future date blocks only the next unread
frontier with a typed `release_date` blocker that carries the exact `YYYY-MM-DD`
day; it never marks the Issue read or excluded and creates no dependency edge.
Unknown, malformed, or cleared dates preserve legacy eligibility.

The persisted gate sequence, projection agreement, and UTC-midnight boundary are
covered by `native/roll-service/src/reading_snapshot_sql/release_gate_tests.rs`;
the deterministic as-of cases live in
`native/roll-service/src/reading_constraints/release_gate_tests.rs`.

## Execution authority

Reading List evaluation is the only execution authority. There is no rollout
setting, environment variable or stored-flag fallback: Queue, Thread
list/detail, ordering, lifecycle, Roll offer, bootstrap and
`POST /api/v2/reading-boundaries` all evaluate the canonical graph.
`threads.is_blocked` is never consulted as permission.

## Prerequisites and exclusions

Reader-authored and unknown-historical prerequisites participate in canonical
execution. Unknown historical prerequisites stay enforced without fabricated
reader origins. A genuinely intended historical restriction with converted
provenance must be explicitly re-authored as a reader-owned prerequisite;
documentation must not infer authorship from an absent generated marker.

A list-local skip is metadata only; the Issue remains available to other lists,
its Thread, and Roll. A collection exclusion removes an Issue from every List and
from Roll eligibility and survives Thread removal. Exclusion writes validate the
resulting complete authoritative graph under the reader lock and roll back a write
whose projected graph is invalid (for example a cycle). An abandoned unread
prerequisite node behind a collection exclusion is bypassed rather than left to
strand its target: incoming-to-outgoing ordering and stored provenance are retained
in the projection (#6744).

## Reader writes and undo

Direct manual Read/Rate is allowed for any exact owned Issue, including blocked,
excluded, later, or inactive Issues. `PATCH /api/v2/issues/{issue_id}` with
`source: "direct"` (or omitted) does not step the die or apply Roll queue
advancement. A direct unread can reactivate a completed Thread and assign it a
queue position; that is separate from Roll advancement. Only a completion with
`source: "roll_offer"` applies Roll rating effects.

Roll-offer rating is bound to the exact Issue on the originating event. It
revalidates ownership, unread state, and pending-offer identity, but eligibility
never gates completion: a changed frontier, queue, or blocked state does not veto
rating the exact offered Issue. An otherwise no-op repeat is rejected, and an
issue-number string never substitutes for an unidentified pending offer. Undo
captures the actual Issue pre-state, preserving unread exclusions and the
original stored counter/pointer on restoration.

## Reader projection and explanations

`GET /api/v2/reading-lists/{list_id}/reader` returns the current authored
membership and marks each entry `read`, `excluded`, `later`, `available`, `blocked`,
or `inactive`. Ownership is checked before loading eligibility, and the reader
never repairs pointers or mutates progress.

Blocked entries carry an explanation naming every active gate and required unread
Issues:

- `strict_order`, `hold`, and `after_previous` name the enforcing List.
- `prerequisite` identifies a reader-authored or unknown-historical requirement.
- `reading_cycle` reports a contained constraint cycle instead of failing the
  whole page.
- An empty frontier reports `No available unread issue` when there is nothing to
  link.

Converted prerequisites are not loaded, so a `Converted prerequisite` explanation
is not reachable in the canonical reader projection.

## Reading boundaries and plans

`POST /api/v2/reading-boundaries` is the canonical bounded batch operation. With
the rollout setting effective it projects the current evaluator result, including
next Issue, live blockers, and editor targets. With the setting off it returns the
legacy-compatible unavailable projection described above.

`GET /api/v2/reading-boundaries/{thread_id}` and the v1 reading-boundary operations
are retired. Their historical associations remain in storage but are not exposed
by a current HTTP operation or loaded by the canonical UI.

## Reading List authoring conflicts

Core Reading List POST/PUT refuse a cyclic projected order with HTTP 422 and
`detail.code: reading_list_cycle`. The `detail.path` edges give issue IDs,
display names, thread IDs when known, and the named list, gate, or prerequisite
responsible for each wait. An edit is not saved on a cycle. The editor keeps
the draft so the reader can revise it, or discard it to keep the saved order.
A create conflict does not create a list. HTTP 409 remains the separate stale
write or predecessor-confirmation contract, not permission to save a cycle.
Other graph operations keep their own documented conflict status.

## Recorded product/runtime discrepancies

These implementation gaps do not redefine the expected product contract:

- A one-candidate pool still creates a random offer and shows **Begin**, while
  manual QA requires **Read Now** without a die roll.
- Completing a Roll rating returns to the idle die view instead of automatically
  rolling the next comic as the manual-QA contract requires.
- The current native service still creates six-hour server sessions and stores
  pending selection in PostgreSQL, while [#4405](https://github.com/JoshCLWren/comic-pile/issues/4405)
  establishes sessionless Roll with browser-owned pending state. Treat the server
  implementation as unresolved compatibility behavior, not the intended final
  boundary.

## Shared CBL definitions (shipped contract)

Global CBL definitions are discoverable and adoptable without cloning. A reader
adopts a shared definition into their own Reading List participation; adoption
does not copy another reader's personal state. Each reader keeps independent
participation, progress, skips/overlap choices, queue membership/position,
dependencies, exclusions, and eligibility derived from their own state.

Only the definition authority may edit the shared definition or replace its
authored order. An authorized edit updates the shared definition (name, mode,
description, ordered entries/gates/checkpoints, or a reviewed source-backed
replacement) for all adopters while leaving each adopter's personal history and
personal choices unchanged. Unauthorized edits are rejected (`403`).

Removing one adoption removes only that reader's participation; the shared
definition and other readers' adoptions/lists remain intact. The shared editor
exposes export of the shared order plus the reader's own mapping, and source-
backed definitions expose a reviewed replacement preview before applying a new
shared order.

Source-backed definitions use catalog identity: the key is
`source_list:<cbl_source_list_id>:<md5(ordered catalog entry identities)>`.
Reader mode, selected subset, exclusions, holds and progress are personal and
never change it. Definition entries mirror catalog identities without a
reader-local issue id; entries still missing an external issue identity stay
as shared unresolved references. Linking happens lazily when a reader adopts:
existing definitions and adoptions are never re-pointed or backfilled, and a
new catalog revision creates a new definition without replacing an earlier
adopter's link. The catalog seed measured 1,714 list files and 338,585 entries,
so forcing ingestion-time relinking would be a full-catalog rewrite that
cannot preserve existing personal links.

## Reconciliation

`GET /api/v2/globalCblDefinitions/{definition_id}/reconciliation` returns a
read-only reconciliation report for a shared definition (identity sequence,
source provenance, conflicts/adoptions/unresolved entries) and the authenticated
caller's personal-state delta by issue identity (read markers, ratings, queue
membership/position, dependencies, exclusions, effective eligibility). Personal
state is scoped to the caller; rollout snapshots are immutable. See
`docs/READING_LIST_RECONCILIATION_REPORT.md` for the operator procedure.

## Validation

Database-backed Rust tests cover the runtime and fail with setup instructions when
`RUST_ROLL_TEST_DATABASE_URL` is unset:

- `native/roll-service/tests/reading_cycle_containment.rs` covers cycles,
  converted-edge containment, and the reader projection.
- `native/roll-service/tests/thread_ordering_v1_http.rs` covers ordering, reader
  entries, and blocker explanations.
- `native/roll-service/tests/reading_boundary_concurrency.rs` covers boundary
  capability and the setting-off path.
- `native/roll-service/tests/thread_issues_v1_http.rs` covers manual-pick
  behavior.
- Unit tests in `native/roll-service/src/roll_pool.rs`,
  `native/roll-service/src/queue.rs`, and
  `native/roll-service/src/reading_constraints.rs` cover replenishing snoozes,
  activation combinations, frontier derivation, and concurrency.

Every native route module also requires a DB-backed HTTP test, enforced by
`node scripts/check_native_route_db_tests.mjs`.

## Edits that would restore an invalid order

Committing a Reading List abandonment compares the graph before and after the
change under the owner lock. Skipping the last strict member can bring back a
natural-series edge. If that creates a new cycle, the commit returns HTTP 409
with the conflicting comics and leaves queue positions, exclusions, list entries
and the operation receipt unchanged. Queue shelving alone does not bypass an
unread prerequisite; durable abandonment preserves the upstream wait through the
excluded issue.

Restoring a Reading List abandonment checks the projected final graph under the
same owner lock used by authoring. A conflict returns HTTP 409 with the named
issues and orders. The abandonment, history, exclusions and queue positions
remain unchanged. Keep the current order by canceling, or explicitly revise one
of the conflicting orders before retrying the restore.

Editing a dependency note leaves execution authority unchanged. For historical
prerequisites without a recorded origin, changing between an inferred-order
marker and an ordinary note would alter whether the prerequisite applies. That
edit returns 409 without changing the note, its provenance or the graph.

Removing a list or confirming a graph repair can reactivate an inferred series
edge. The guard compares the actual directed edges internal to cycles before
and after the proposed change, using the canonical graph's bounded cycle
analysis. A repair may leave a separate existing cycle intact, but cannot add a
cyclic edge. If the remaining graph cannot be assessed within the budget, the
write is refused rather than assuming it is safe; no repair receipt is recorded.

An exact ComicVine identity may be the only evidence tying an Issue to a
volume exclusion. Editing that mapping, or importing into an already-owned
Thread, must not expose a conflicting order. A refused change leaves the
confirmed mapping, durable exclusions, and prior reading history intact.
Owner-scoped mapping operations use the locked projection; this does not cover
shared metadata hydration or historical membership migrations that can affect
several readers at once.
