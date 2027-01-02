# Read once per action: plan (#7616)

Status: plan for owner review. This document changes no code.
Part of #7590 and #7500. Refs #7614.

All byte and count figures here are a **pre-#7614 estimate**. They come
from code reading and from the numbers in #7616 and #7614. The `db_bytes`
log from #7614 replaces them when it lands.

## Goal

One user action (roll, snooze, rate, mark read) moves at most 100 KB of
database data for a 1,000-series library. The browser gets a few KB back.

The rules do not change. The database keeps no cache or projection table.
The change is what the server loads and how often it loads it.

## Where the bytes go today

### The snapshot

`snapshot_ctes()` and `snapshot_projection()` in
`native/roll-service/src/reading_snapshot_sql.rs` build one JSON value for
the whole library. For a 1,000-series library it is about 2.4 MB
(pre-#7614 estimate): issues 1.4 MB, issue volumes 0.57 MB, entries
0.19 MB, threads 0.17 MB.

The server loads it through these entry points:

| Loader | File |
|---|---|
| `load_core_transaction`, `load_core_inputs` | `reading_inputs.rs` |
| `load_option_inputs`, `load_option_inputs_contained`, `load_validated_contained_in_transaction`, `load_inputs_in_transaction` | `option_inputs.rs` |
| `load_option_diagnostics` | `option_inputs.rs` |
| `reading_graph::diagnostics::load` (compact snapshot) | `native/roll-service/src/reading_graph/diagnostics.rs` |
| `eligible_statement()` (snapshot inlined in one statement) | `roll_resources.rs` |
| cutover reconciliation | `native/roll-service/src/global_cbl/cutover.rs` |

### Routes and writers that load it

Reads (the browser calls these again after each action):

| Route family | Function | Loads per request |
|---|---|---|
| Roll eligible ids | `roll_resources::eligible_issue_ids` | 1 |
| Roll offer | `roll_offer::offer`, `unsnooze` | 1 (compact, inside the write transaction, #7814); 2 when nothing can be rolled because of a reading loop, to name its lists |
| Queue pages | `queue::eligible_thread_ids`, `safe_position_rank` | 1 |
| Thread list and detail | `threads::list_threads`, `get_thread_detail`, `thread_list_pages::list_stale_page` | 1 |
| Thread ordering details | `thread_ordering::blocking_details` | 1 |
| Reading List reader | `reading_list::read_reading_list` | 1 (contained) |
| Reading boundary | `reading_boundary::get_reading_boundary_explanations` | 1 (compact, plus names for only the issues it mentions, #7864) |
| Reading graph | `reading_graph::reading_graph` | 1 (frontier diagnostics) |
| Read Next | `read_next::read_next` | 1 (compact, only the series connected to the rated one, plus one row of names, #8383) |

Roll die state (`roll_resources::die_state`) does not load the snapshot.

Writes:

| Writer family | Functions | Loads per request |
|---|---|---|
| Mark read, rate | `issue_service` (eligible ids), `issue_mutation::graph_preflight`, `preview_projection` | 2 |
| Prerequisite switch | `roll_switch_prerequisite::switch` | 1 |
| Stop reading, lifecycle | `stop_reading_support` (3 paths), `thread_lifecycle::canonical_eligibility_inputs` | 1 to 2 |
| Thread issues | `thread_issues::display_position`, `migrate_to_issues_simple`, `select_manual_pick` | 1 |
| Queue reposition | `queue::reposition` | 1 |
| Dependencies | `dependencies::graph_preflight` | 1 |
| Reading Lists | `custom_cbl::graph_preflight`, `validate_projection`, `write_guard::delete_list` | 1 |
| Reading graph repair | `reading_graph` repair | 1 |
| Catalog and identity | `write_guard::before_issue_identity_change`, `validate_transition`, `shared_catalog::snapshot`, `catalog_commit::before_overlap_volume_change`, `issue_identity_cbl_reading_graph_preview::load` | 1 |
| Imports | `comicvine_v2::import_series`, `issue_import::import_issue` | 1 |
| Release sync | `release_sync::sync_released_issues_for_user_until` | 1 |
| Abandonment preview | `native/roll-service/src/reading_abandonment/store/mod.rs` `preview_with_inputs` | 1 |

### What the browser refetches after one action

`frontend/src/query/cacheEffects.ts` re-exports one file per area.

- After a roll, `refetchRollScopedResources` (`rollCacheEffects.ts`)
  refetches die state, eligible ids and roll issue cards.
- After a read or a rating, `invalidateReadingEligibility`
  (`readingProgressCacheEffects.ts`) invalidates 12 query families:
  threads, issue cards, queue, completed pages, roll eligible ids, roll
  issue cards, die state, last read, dependencies, reader context,
  Reading Lists and activity. Each mounted query refetches.
- After a prerequisite switch, `invalidateAfterRollPrerequisiteSwitch`
  invalidates dependencies, die state, eligible ids, roll issue cards,
  last read and queue pages.

One click on the Roll page with the queue and a Reading List mounted
causes the write's own 1 to 2 loads plus about 5 snapshot-backed
refetches. Some of those refetch more than one page. That is how one
action reaches about 20 loads and about 50 MB (pre-#7614 estimate).

### Columns that ship but no rule reads

`option_inputs.rs` deserializes the snapshot into `ThreadRow`,
`IssueRow` and the other row types. Compared with the SQL:

- `owned_threads.catalog_series_id` ships and `ThreadRow` drops it.
- `owned_issues.catalog_issue_id` ships and `IssueRow` drops it.
- `provider_on_sale_date` runs one correlated subquery per issue and
  parses `metadata_json` as JSON. The typed ComicVine columns from #7578
  (#7576, #7577) replace it.
- `to_jsonb(row)` writes every key name on every row. For issues the key
  names are about half of each row. Arrays of values in a fixed order
  ship about half the bytes for the same rows.

## Plan

The plan has three parts. Each part stands alone and lowers bytes
without the others.

### Part 1: read once per action

1. A mutation loads the snapshot at most once. It validates and projects
   from the same load. The double loads in `issue_mutation`,
   `write_guard::delete_list` and reading graph repair go first.
2. A write returns what the UI shows next. The client fills its caches
   from the response (#7512 to #7515). The client stops the broad
   `invalidateReadingEligibility` refetch for that write.
3. One request returns the roll result (#7497).
4. The client refetches the eligible pool only when the pool version
   changes (#7501, `ETag` and `304`).

### Part 2: walk the graph, do not load it

A roll asks one question: which frontier issues are unblocked. The
frontier is at most one next-unread issue per active series
(`threads.next_unread_issue_id`) plus the active Reading List positions.

1. Add a `reading_edges` view (a view, not a table). It is the union of
   series order, Reading List order and gates, reader prerequisites
   (`dependencies`) and exclusions, each as `source_issue_id`,
   `target_issue_id` and edge kind.
2. Start from the frontier. Walk incoming edges with `WITH RECURSIVE`
   until a read issue or a satisfied gate. Stop at the same caps the
   engine uses now (`MAX_ANALYSIS_NODES_VISITED` = 8,192 and
   `MAX_ANALYSIS_EDGES_FOLLOWED` = 32,768 in
   `native/roll-service/src/reading_constraints/recovery_bounds.rs`). Return only the visited
   issues and edges.
3. The Rust engine (`reading_constraints.rs`, `reading_graph.rs`) runs
   the same rules over that subgraph.
4. A write walks forward from the touched issue to what it unblocks.
5. The queue reads pages with a keyset walk. It stops when it has N
   eligible threads.
6. Add the indexes the walk needs, checked with the #7593 index-path
   helper: `dependencies(target_issue_id)`,
   `dependencies(source_issue_id)`, `custom_cbl_entries(list_id, position)`
   and `issues(thread_id, position)`.

Proof: a property test builds random fixture graphs (chains, cycles,
gates, cross-series prerequisites, exclusions). For each graph, the
subgraph result must equal the full-snapshot result: the same eligible
set and the same reasons. The full snapshot stays only as this test
oracle.

### Part 3: ship less per read

1. Drop the columns no rule reads (see the list above).
2. Ship rows as arrays of values in a fixed order, not as JSON objects.
3. Use the typed ComicVine columns (#7578) in place of the
   `metadata_json` subquery.
4. A route that needs one series or one list loads only that slice:
   issue cards, one queue page, the reading boundary of one thread.

## Child issues

File these after the owner approves this plan. Each one is `Part of
#7616`. Each one has an integration test that counts snapshot loads per
request (at most 1) and checks the logged `db_bytes` for a 1,000-series
fixture library (at most 100 KB). Bytes are deterministic, timings are
not.

| # | Child | Depends on | Files it owns |
|---|---|---|---|
| C1 | `db_bytes` load counter in test builds | #7614 | `native/roll-service/src/option_inputs/timing.rs`, new test helper |
| C2 | One load per mutation: `issue_mutation` | C1 | `issue_mutation.rs` |
| C3 | One load per mutation: Reading List writers | C1 | `custom_cbl.rs`, `native/roll-service/src/reading_graph/write_guard.rs` |
| C4 | One load per mutation: reading graph repair | C1 | `reading_graph.rs` |
| C5 | Write responses fill client caches: read and rate | C2, #7512 to #7515 | `readingProgressCacheEffects.ts` and its route |
| C6 | Drop unused snapshot columns and ship arrays | C1, #7578 | `reading_snapshot_sql.rs`, `option_inputs.rs` row types |
| C7 | `reading_edges` view and walk indexes | C1 | one new migration |
| C8 | Subgraph loader and property test oracle | C7 | new `reading_subgraph/` module |
| C9 | Roll eligible ids on the subgraph | C8, #7501 | `roll_resources.rs` |
| C10 | Queue keyset walk | C8 | `queue.rs` |
| C11 | Thread list and detail on per-series slices | C8 | `threads.rs`, `native/roll-service/src/threads/thread_list_pages.rs` |
| C12 | Reading List reader on the list slice | C8 | `reading_list.rs` |

C2, C3 and C4 run in parallel. C9 to C12 run in parallel after C8. No two
parallel children share a file.

## Out of scope

- No cache or projection tables.
- No change to the reading rules.
- No upgrade of the Neon plan.

## Decisions in this plan

1. C1 is its own issue. #7614 owns the production `db_bytes` log. C1
   only adds the test-build counter that the child tests assert on.
2. C6 drops the unused columns and ships arrays first. It replaces the
   `metadata_json` subquery only after #7578 lands.
