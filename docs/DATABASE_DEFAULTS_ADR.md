# ADR: Database defaults - no JSON data, no fake FKs, indexed FKs, index-path reader queries, retention

**Status:** Accepted as the specification for the mechanical guards in
[#7592](https://github.com/JoshCLWren/comic-pile/issues/7592) and
[#7593](https://github.com/JoshCLWren/comic-pile/issues/7593)
**Date:** 2026-12-20
**Decision owner:** JoshCLWren
**Epic:** [#7590](https://github.com/JoshCLWren/comic-pile/issues/7590)
**Applies to:** `native/migrate/migrations/` and `native/roll-service/`

ADR home follows the existing convention: Comic Pile keeps ADRs at the root of
`docs/` with descriptive names and a `Status` / `Date` / `Decision owner`
header, as in [Reading Graph ADR](READING_GRAPH_ADR.md) and
[Reading List Execution ADR](READING_LIST_EXECUTION_ADR.md). There is no
numbered `docs/adr/` directory, so this ADR does not invent one.

## Context

The owner set database defaults for all future schema work on 2026-12-20:
"we should stop full table scans and json", "no fake fkeys", "There's a few best
practices we should be following by default". Production evidence from the same
day shows why:

- JSON parsing sits behind nearly every slow reader query: creator coverage
  **5.8-7.0 s**, affinity **3.5 s**, roll snapshot **1.0-2.0 s**, creator
  candidate threads **1.7 s**, cover URLs **0.5 s** (#7575), the activity page
  **410 ms**, of which **408 ms** is a JSON self-join over 370 snoozes x ~2,900
  rolls = **140,051 heap pages** and **171K buffer hits** (#7587), and the queue
  page **0.8-1.5 s** (#7590). `GET /creators/summaries` returned **503 on 6 of
  8 calls** and **5.8-6.2 s** when it succeeded (#7502).
- Expired undo snapshots were never deleted: `snapshots` was **193 MB of a
  505 MB database**, with **18,679 of 19,669 rows expired** (~155 MB) (#7588).
- The live schema carries JSON id lists, polymorphic `target_id` columns and
  foreign keys without supporting indexes (audit below).

The rules are written to be encoded as tests. #7592 owns the schema guard,
#7593 the query-plan guard. This ADR is the spec they encode; it does not
replace their tests.

## Decision

### R1 - No queryable data in JSON

**Rule.** A `json`/`jsonb` column may hold only a write-once payload that is
written and read as a whole by primary key or owning row. It must never be used
as relational data. Specifically, no statement may extract a key from JSON to:

1. select or join another row (`JOIN ... ON value = json->>'key'`, a lateral
   `jsonb_array_elements` feeding a join, or the equivalent in Rust);
2. filter, order or group (`WHERE json->>'key' = $1`, `ORDER BY`,
   `GROUP BY`, `DISTINCT ON`);
3. back an index, unique constraint or foreign-key-like reference;
4. carry an id list that the application treats as membership. Use a join
   table.

This applies equally to SQL and Rust. Parsing a key in Rust to drive a
relational lookup is the same violation as doing it in SQL.

**No payload exception** (owner, 2026-12-29: "Convert them too"). Write-once
envelopes (undo snapshots, API receipts, provider evidence, preview blobs) move to
typed storage as well. Until converted they carry `legacy: #N` for an open fix
issue. A raw provider payload kept as an unread archive is the one JSON that
stays.

**Why.** The numbers in Context; the same fact stored under different JSON keys
depending on import vintage (credits in `creator_credits` / `person_credits` /
`raw_provider_payload.person_credits`; volume in `volume_id` / `volume.id`) is
what makes every read path slow and fragile.

**Current violations (6 of 34 JSON columns; Appendix B has every column).**
`external_identities.metadata_json`, `events.context`,
`custom_cbl_entries.checkpoint_target_issue_ids`,
`global_cbl_definition_entries.checkpoint_target_issue_ids`,
`global_cbl_definition_unresolved_references.evidence_json`,
`custom_cbl_source_links.selections_json`.
Three more columns are payloads with Rust-side key access and remain part of the
owner decision: `snapshots.session_state`,
`snapshots.thread_states`, `threads.manual_creator_credits`. The two
`snapshots` columns are now typed tables, and #7656 drops the JSON columns.
`events.recommendation_context` is typed storage now; release 2 (`U1798881364`)
drops the JSON columns.

**Enforcement.** #7592: any `json`/`jsonb` column fails unless its column
comment starts with `legacy: #<issue>` pointing at an open issue (or an
owner-approved payload marker after the decision). #7585 adds the
`metadata_json` archive-read guard for the #7575 path.

### R2 - No fake foreign keys

**Rule.** Every column that holds another row's id is a real `FOREIGN KEY` with
an explicit `ON DELETE` action. This covers `*_id` columns of integer, bigint,
array or JSON type. No id lists in JSON or arrays; no `target_type` +
`target_id` pairs. Where a row can belong to one of several parents, use an
exclusive arc: one nullable FK column per parent plus
`CHECK (num_nonnulls(a_id, b_id, ...) = 1)`.

Three exception classes exist, and only these:

- **External provider ids.** An id owned by ComicVine, Metron or another
  external system is not a local FK. Name it `<provider>_..._id` and mark it
  `COMMENT ON COLUMN ... IS 'external-id'`. It must never be joined to a local
  table.
- **Retired local ids.** A local id whose owning table has been removed has no
  live target (`sessions` was dropped by
  `U1797800098__drop_obsolete_sessions_storage.sql`, #5886). Null the existing
  values and mark the placeholder column `COMMENT ON COLUMN ... IS
  'retired-id'`. Never join it or reuse it for a live local id; drop the column
  in a separate drop migration when compatibility allows. This is not an
  immutable-audit exemption: ids of deleted rows are not kept (owner audit,
  #7598).
- **Polymorphic references.** These are not exempt: convert them to an
  exclusive arc. Until converted they carry `legacy: #<open issue>`.

Snapshot/ledger references are not automatically exempt. They need an explicit
owner decision recorded here (Amendment) or a `legacy:` marker to their fix
issue.

**Why.** A fake FK is an orphan waiting to happen: deleting the parent leaves a
dangling id, joins silently miss rows, and the planner cannot use FK
information. Id lists in JSON cannot be indexed or constrained at all.

**Current violations (19 `*_id` columns without FK; Appendix C classifies
each).** Nine need a real FK (#7598), two are polymorphic (#7597 and follow-on),
the typed reader-history archive references are history-preserving
`ON DELETE SET NULL` foreign keys that keep the archived row and drop only the
deleted link, while `reader_history_events_archive.session_id` is a retired
local id whose target was removed and is nulled and marked `'retired-id'`
(#8312), four are snapshot ledgers (open decision), one is an external Metron id.

Additionally, the surviving id-list columns are
`custom_cbl_entries.checkpoint_target_issue_ids`,
`global_cbl_definition_entries.checkpoint_target_issue_ids`,
`roll_tag_filters.include_tag_ids`,
`roll_tag_filters.exclude_tag_ids` (#7595, #7596, #7597), plus the undo-ledger
payload `issue_duplicate_reconciliations.duplicate_issue_ids` (open decision).
`threads.blocked_by_issue_ids` / `blocked_by_thread_ids` named in the epic are
still present in production as unused leftovers from the Python app; migration
`U1797968542__drop_unused_thread_blocked_columns.sql` (#7594) drops them.
`sessions.snoozed_thread_ids` is gone: migration
`U1797800098__drop_obsolete_sessions_storage.sql` removed the `sessions` table
and that column. The typed replacement is `thread_snoozes`
(`U1798047996__thread_snoozes.sql`): foreign keys to `users` and `threads`,
both `ON DELETE CASCADE`, primary key `(user_id, thread_id)`, an index on
`(user_id, snoozed_until)`, and an index leading with `thread_id`.

**Enforcement.** #7592: every `*_id`/`*_ids` column (integer, bigint, array,
JSON) fails without an FK constraint, an `external-id` comment, or a
`legacy: #<open issue>` comment.

### R3 - Every FK is indexed

**Rule.** Every FK constraint has an index on the referencing table whose
leading column (or leading column list, in order, for a composite FK) is the FK
column list. An index that merely contains the FK column in a non-leading
position does not count.

A partial index is allowed when its predicate is implied by equality on the FK
columns, for example `WHERE col IS NOT NULL` for a nullable FK. This is the
#7587 precedent: the rating join was fast (2 ms) only because an expression
index existed, while the snooze join had none (408 ms).

**Why.** PostgreSQL uses the referencing-side index for `ON DELETE CASCADE` /
`SET NULL` checks and for parent lookups. Without it, deleting one parent can
scan the whole child table, and reader queries that join on the FK fall back to
sequential scans.

**Current violations (38 constraints on 37 columns; Appendix D).**
`threads.next_unread_issue_id` is counted twice because it has two FK
constraints (to `issues(id)` and `issues(thread_id, id)`). Fix owner: #7599.

**Enforcement.** #7592: for every row in `pg_constraint` with `contype = 'f'`,
require an index in `pg_index` on `conrelid` whose leading `indkey` columns
match `conkey`.

### R4 - No full table scans on reader paths

**Rule.** Every reader-scoped query must be answerable through an index. In a
DB-backed test, run:

```sql
SET LOCAL enable_seqscan = off;
EXPLAIN (FORMAT JSON) <the reader query>;
```

and fail if the plan contains a `Seq Scan` on a table that grows with users or
issues. With sequential scans disabled, PostgreSQL only falls back to one when
no index can serve the query, so the check is deterministic even on tiny
fixtures. Reader tables named by #7593: `issues`, `threads`, `events`,
`external_identities`, `issue_external_identity_mappings`, `snapshots`,
`custom_cbl_entries`. Reader queries: roll snapshot, roll offer inputs, queue
page, creator summaries, activity, issue list.

There is no numeric time budget. The gate is the plan shape, not milliseconds
(AGENTS.md: no numeric per-route SQL budgets).

**Why.** A seq scan is invisible on a test fixture and fatal at production
size. The unindexed predicates already visible in code include
`sessions.pending_issue_id` / `pending_thread_id` (`reading_session_write.rs:26`),
`reading_order_items.reading_order_id` (`reading_orders.rs:56,64,66`;
`thread_ordering.rs:859,874`), `events.issue_id` / `thread_id` (`activity.rs`),
and `threads.next_unread_issue_id` (`thread_issues.rs:597`).

**Enforcement.** #7593 adds `assert_index_path(client, sql, params, tables)` in
`test_support`, applies it per module, and marks a failing query
`#[ignore = "#<open issue>"]` only when the fix belongs to another open issue.

### R5 - Retention for growing tables

**Rule.** Every table with time-lived rows has a purge path:

1. Preferred: delete expired rows in the same transaction as a write to that
   table, so no cron is needed (#7588 pattern:
   `DELETE FROM snapshots WHERE user_id = $1 AND expires_at < now()` inside the
   snapshot insert transaction).
2. If (1) is impossible, a scheduled job with a named owner, documented in the
   migration or the table's comment.
3. A new migration that adds `expires_at` (or an equivalent retention column)
   must include the purge, or reference an open purge issue.
4. Append-only archives with no expiry need an explicit retention policy. The
   reader-history journal is owner-maintenance-only by design
   (`V24__reader_history_protection.sql`): it is permanent archive, not
   disposable state.
5. Retention policy for `reader_history_records` (#7618): the journal keeps
   the rows of every live account with no time limit. A row leaves the
   journal only when `purge_account` removes its account. `account_purges`
   records each purge (reason, time and removed history rows). It holds no
   account id and no reader data. It has no time limit.

**Why.** `snapshots` grew to 193 MB with 18,679 expired rows because nothing
deleted them (#7588). `revoked_tokens`, `issue_read_operations` and
`issue_duplicate_reconciliations` have the same shape today (Appendix E).

**Enforcement.** #7592 extends its schema guard to retention; no separate
issue is required. For every table in the migrated test catalog that has an
`expires_at` column, or a column its table comment declares as
`retention: <column>`, the guard requires one of:

1. a write-time sweep: a `DELETE FROM <table>` under `native/roll-service/src`
   whose statement also names the retention column (the #7588 pattern: delete
   expired rows inside the writer's transaction);
2. a scheduled purge: a table comment `retention: scheduled <owner> <schedule>`
   naming the job owner and cadence; or
3. a temporary `legacy: #<open purge issue>` comment on the retention column,
   which the existing closed-issue check removes when the purge lands.

A migration that adds a retention column without one of these fails in the same
PR. #7588 supplies the first write-time sweep (`snapshots`). Existing tables in
Appendix E without a real purge carry `legacy: #7590` until the owner assigns a
fix lane. The guard derives the table set from the catalog and the purge set
from the code; it is not a new allowlist, so parallel lanes do not edit one
shared file.

### R6 - Keep automated test data out of production

Run automated tests against disposable databases, never production. For
authorized production QA, use a named QA account such as `torque`, not a
generated user. [The cleanup receipt](https://github.com/JoshCLWren/comic-pile/issues/7589)
records 21,476 generated accounts removed. Check the target database before
running a fixture or cleanup; #7589 tracks the production-data safeguard.

To remove a whole account, call `public.purge_account(user_id, reason)` from
the migration role (#7618). It is the one sanctioned path past the
reader-history and CBL snapshot guards:

1. It refuses an empty reason, a missing account, and an account that authors
   a reading-order definition that other readers adopted.
2. It writes an `account_purges` row for its own transaction, then sets the
   transaction-local `comic_pile.account_purge` setting. The row does not keep
   the account id. Do not write an account id or name in the reason.
3. The guards accept the setting only when that audit row exists. The setting
   alone opens nothing, and PUBLIC cannot run the function or write the audit
   table.
4. It deletes the account and its private rows without an archive copy, then
   deletes the account's earlier journal rows.

Do not disable the triggers for a cleanup.

### R7 - Page with keysets, not offsets

List endpoints use a cursor with a stable tie-breaker. Seek after the last
returned key rather than reading and discarding earlier rows with SQL `OFFSET`
or Rust `.skip()`. #7605, #7606 and #7607 identify the affected list paths;
#7608 owns the CI guard and its negative fixture.

### R8 - Budget bytes per reader action

On a 1,000-series fixture, a normal reader action must read at most **100 KB**
from the database and return only a few KB to the browser. Assert the database
budget with the per-request `db_bytes` counter (#7614), not a stopwatch or the
size of the HTTP response. Those measure different things. Before this work,
the Roll path transferred a roughly 2.4 MB library snapshot on one load.

### R9 - Bound work by the requested page or die

Use keyset pages and traverse only the relevant graph from those page or die
items (#7616). With the same requested items and relevant edges, growing the
library fixture tenfold must not increase `db_bytes`; #7614's counter makes
that regression measurable. Do not hide a whole-library read behind a cache,
projection table or materialized view. A plain view for readability is fine.

### R10 - Expand first; drop separately

Add the new schema without removing or rewriting existing rows. Copy existing
data and keep both representations in sync during the transition; switch the
reads and verify them before retiring the old representation. The first
migration must not use `DROP`, `ALTER ... DROP`, `UPDATE` or `DELETE` against
existing data or objects. A later, separate drop issue must prove no remaining
references before removal. #7592 owns the guard: a migration containing a
drop must be named `U*__drop_*.sql` and reference its drop issue. This is the
[owner's amendment](https://github.com/JoshCLWren/comic-pile/issues/7617#issuecomment-7894589137),
not authorization to perform a production migration.

## Exceptions and amendments

- An exemption lives next to the column it describes, never in a shared
  allowlist: `COMMENT ON COLUMN t.c IS 'external-id'`, `'retired-id'`, or
  `'legacy: #<open issue>'`. This follows AGENTS.md "Design for parallel work":
  co-locate the declaration with the code it describes.
- `retired-id` is the owner-audited #8312 classification for a local id whose
  target table was removed and whose stored values were nulled. It is not an
  immutable-audit exception: ids of deleted rows are not kept (owner audit,
  #7598).
- `legacy:` must point at an **open** issue. The guard also fails when that
  issue closes, so a fix cannot land without deleting its exemption.
- A new exception class requires an amendment to this ADR approved by the
  owner. Do not silently broaden `external-id` or `legacy:`.
- `external-id` is only for ids in an external namespace. A local table id is
  never external.

## Transition

- #7592 lands the guard and one migration marking today's violations
  `legacy: #N` against the fix issues in #7590 and #7575.
- #7575 children in flight may add JSON or unindexed columns while their
  migrations are landing; #7592 marks those against the child issue. The
  closed-issue check forces the marker's removal when the child closes.
- #7587 (activity links) and #7588 (snapshot purge) are in flight and are
  referenced, not duplicated, by this ADR.
- New migrations must comply from this ADR's merge forward; `legacy:` is for
  existing debt, not new work.

## Appendix A - Audit method and headline counts

**Method.** Static DDL parsing of the 43 files in
`native/migrate/migrations/` at live `main`
`d63b7c8bd73b84d32b3ed8627c00b954534f997d` (2026-12-20), in the same
numeric-prefix order used by
`native/roll-service/src/test_support/migration_order.rs` (`V<n>` and
`U<epoch-seconds>` sort by number, so all `U` files follow `V24`). A throwaway
parser (not committed) read every `CREATE TABLE`, `ALTER TABLE ... ADD/DROP
COLUMN`, `ADD CONSTRAINT` (FK, PK, UNIQUE, including statements inside `DO $$`
blocks), `CREATE INDEX` (with or without `USING`, `IF NOT EXISTS`, partial
`WHERE`) and `DROP TABLE/COLUMN`, applied drops in order, and computed the final
catalog.

**No database was started for this audit.** It is pure static DDL parsing: no
Postgres, no migration run, no `EXPLAIN` executed in this lane. The issue
accepts a static DDL audit, and this lane's owner event-loop rule forbids local
test execution. Spot checks against the raw DDL were done by hand for
`collection_exclusions`, `reading_order_items`, `performance_metrics`,
`reading_abandonment_entries` and `thread_release_follows`. A reviewer can
confirm the counts against a migrated database with the queries below.

One migration landed after the snapshot: `U1797783292__user_special_faces_enabled.sql`
(#7528) adds `user_preferences.special_faces_enabled boolean NOT NULL DEFAULT
false`, so the current catalog is 44 migration files and 638 columns; no table,
FK, index, JSON column or retention column changed. The three sampled findings
(JSON column read relationally, `*_id` without FK, FK without a leading index)
were re-verified unchanged at merged main
`ca1ab4527f39205ee82d65125850100658e7db15`. #7592's guard, not this table, is the
living check.

| Measure | Count |
| --- | --- |
| Migration files parsed | 43 |
| Tables in the final catalog | 69 |
| Columns in the final catalog | 637 |
| FK constraints | 120 |
| Indexes (including PK/UNIQUE-backed) | 283 |
| `json`/`jsonb` columns | 35 |
| Integer `*_id` columns without FK | 20 |
| FK constraints without a leading index | 38 (37 columns) |
| Tables with `expires_at` | 5 |

Reviewer spot-check queries (run on a migrated DB, not run here):

```sql
-- JSON columns
SELECT table_name, column_name, data_type FROM information_schema.columns
WHERE table_schema = 'public' AND data_type IN ('json','jsonb') ORDER BY 1,2;

-- *_id columns without a FK
SELECT c.table_name, c.column_name, c.data_type
FROM information_schema.columns c
WHERE c.table_schema = 'public' AND c.column_name ~ '_ids?$'
  AND c.data_type IN ('integer','bigint','smallint','ARRAY','json','jsonb')
  AND NOT EXISTS (
    SELECT 1 FROM pg_constraint k
    JOIN pg_attribute a ON a.attrelid = k.conrelid AND a.attnum = ANY (k.conkey)
    WHERE k.contype = 'f' AND k.conrelid = to_regclass(c.table_name)
      AND a.attname = c.column_name);

-- FK constraints whose leading columns are not an index
SELECT k.conrelid::regclass, k.conname
FROM pg_constraint k
WHERE k.contype = 'f' AND NOT EXISTS (
  SELECT 1 FROM pg_index i
  WHERE i.indrelid = k.conrelid
    AND (i.indkey::int2[])[0:array_length(k.conkey,1)-1] = k.conkey);
```

The third query is the shape #7592 should encode (with composite-FK handling
spelled out).

## Appendix B - JSON columns (34)

Verdicts: **Violation** = key-extracted for a relational access or used as an id
list; **Payload** = read/written whole, no relational key access found;
**Borderline** = Rust-side key access on a payload, part of the owner decision.
Exemptions are pending; #7592 marks every row `legacy:` until fixed or approved.

| # | Column | Type | Verdict | Evidence / owner |
| --- | --- | --- | --- | --- |
| 1 | `catalog_commit_receipts.response_json` | json | Payload | Normalized into `catalog_commit_receipt_series`, `catalog_commit_receipt_issues`, `catalog_commit_receipt_covers` and `catalog_commit_receipt_refused_rows` (#7648, #7674); reads come from the typed rows and JSON stays as the dual-written rollback copy until drop issue #7661 |
| 2 | `cbl_adoption_receipts.response_json` | jsonb | Payload | Normalized into `cbl_adoption_receipt_positions` and `cbl_adoption_receipt_overlap_decisions` (#7648, #7674); replay rebuilds from those rows plus the live list and JSON stays as the dual-written rollback copy until drop issue #7661 |
| 3 | `custom_cbl_entries.checkpoint_target_issue_ids` | json | **Violation** | Issue-id list unnested in SQL (`V13:50`); parsed to gate entries (`reading_list_replacement.rs:214`) - #7596 |
| 4 | `custom_cbl_replacement_snapshots.after_state_json` | jsonb | Payload | Write-once snapshot |
| 5 | `custom_cbl_replacement_snapshots.before_state_json` | jsonb | Payload | Write-once snapshot |
| 6 | `custom_cbl_replacement_snapshots.response_json` | jsonb | Payload | Stored response, read whole |
| 7 | `custom_cbl_replacement_snapshots.undo_response_json` | jsonb | Payload | Stored undo response, read whole |
| 8 | `custom_cbl_source_links.overlap_decisions_json` | jsonb | Payload | Read whole (`native/roll-service/src/global_cbl/adoption.rs:41`) |
| 9 | `custom_cbl_source_links.selections_json` | jsonb | **Violation** | `selections_json -> 'adopted_issue_ids'` (`native/roll-service/src/issue_identity_cbl_reading_graph_preview/source_update.rs:19`) |
| 10 | `delivery_records.metadata_json` | json | Payload | No relational reader found; entries copied into `delivery_record_metadata` (#7653); column dropped by `drop_retired_json_columns` (#7662) |
| 11 | `events.context` | json | **Violation** | Joined/filtered by key (`activity.rs:352-373`, `undo_apply.rs:458-460`); expression unique index `V1:3294` - #7602 |
| 12 | `events.recommendation_context` | json | Dropped | Typed storage (`event_recommendation_contexts` / archive twins); JSON dropped by #8272 release 2 (`U1798881364`) |
| 13 | `events.rolling_recommendation_context` | json | Payload | No relational reader found |
| 14 | `external_identities.metadata_json` | json | **Violation** | Key-extracted in hot SQL: `reading_snapshot_sql.rs:36-37,76-77,161-162`; `native/roll-service/src/library_search/sql.rs:23,121-124`; `native/roll-service/src/threads_maintenance/sql.rs:118-120`; `native/roll-service/src/series_publication/sql.rs:21`; `reading_boundary.rs:655` - #7575 |
| 15 | `global_cbl_definition_entries.checkpoint_target_issue_ids` | json | **Violation** | Unnested and joined to `issues` (`native/roll-service/src/global_cbl/participation.rs:82`) - #7596 |
| 16 | `global_cbl_definition_unresolved_references.evidence_json` | jsonb | **Violation** | Filtered by `->> 'scope'` (`native/roll-service/src/global_cbl/adoption.rs:69`; `domain.rs:159,370,384`) #7658: the app no longer writes or reads this column. Typed `mapping_evidence` rows hold the data, and a later change drops the column. |
| 17 | `global_cbl_migration_snapshots.snapshot_json` | jsonb | Payload | Read whole (`native/roll-service/src/global_cbl/reconciliation_loader.rs:40,52`) |
| 18 | `global_cbl_personal_state_snapshots.definition_identity_sequence` | jsonb | Payload | Snapshot payload |
| 19 | `global_cbl_personal_state_snapshots.personal_state_json` | jsonb | Payload | Read whole into a struct (`reconciliation_loader.rs:155`) |
| 20 | `global_comicvine_issue_mappings.evidence_json` | jsonb | Payload | Written/read as evidence, no key predicate #7658: the app no longer writes or reads this column. Typed `mapping_evidence` rows hold the data, and a later change drops the column. |
| 21 | `global_comicvine_mapping_conflicts.evidence_json` | jsonb | Payload | Evidence payload #7658: the app no longer writes or reads this column. Typed `mapping_evidence` rows hold the data, and a later change drops the column. |
| 22 | `global_comicvine_series_mappings.evidence_json` | jsonb | Payload | Evidence payload #7658: the app no longer writes or reads this column. Typed `mapping_evidence` rows hold the data, and a later change drops the column. |
| 23 | `issue_duplicate_reconciliations.details` | jsonb | Payload | Undo details; column dropped by `drop_retired_json_columns` (#7662) |
| 24 | `issue_duplicate_reconciliations.undo_snapshot` | jsonb | Payload | Undo payload; column dropped by `drop_retired_json_columns` (#7662) |
| 25 | `issue_external_identity_mappings.evidence_json` | json | Payload | Written as evidence (`release_sync.rs:407`), no key predicate #7658: the app no longer writes or reads this column. Typed `mapping_evidence` rows hold the data, and a later change drops the column. |
| 26 | `reader_history_records.row_data` | jsonb | Payload | Normalized into typed per-source archive tables (`reader_history_issues`, `reader_history_threads`, `reader_history_events_archive`, `reader_history_issue_mappings`, `reader_history_series_mappings`, plus correction and read-item tables) (#7640); reads come from the typed rows and JSON stays as the dual-written rollback copy until drop issue #7657 |
| 27 | `reading_abandonment_operations.preview` | json | Payload | Normalized into `reading_abandonment_preview_*` (#7652); column dropped by `drop_retired_json_columns` (#7662) |
| 28 | `recommendation_contexts.candidate_factors` | json | Payload | Normalized into `recommendation_candidates` / `recommendation_candidate_factors` (#7646, #7670); column dropped by `drop_recommendation_candidate_factors` (#7660) |
| 29 | `release_sync_runs.failures` | jsonb | Payload | Run report; normalized into `release_sync_run_failures` (#7655); column dropped by `drop_retired_json_columns` (#7662) |
| 30 | `release_sync_runs.user_failures` | jsonb | Payload | Run report; normalized into `release_sync_run_failures` (#7655); column dropped by `drop_retired_json_columns` (#7662) |
| 31 | `releases.provenance_json` | json | Payload | Validated in Rust as a release-note object (`releases.rs:601-686`); dual-written beside the typed `release_provenance` tables (#7645) until the drop issue (#7656-7662) |
| 32 | `snapshots.session_state` | json | Borderline | Undo restore payload. Normalized into the `snapshot_*` tables (#7639) and dropped (#7656) |
| 33 | `snapshots.thread_states` | json | Borderline | Undo restore keyed by thread id. Normalized into the `snapshot_*` tables (#7639) and dropped (#7656) |
| 34 | `threads.manual_creator_credits` | json | Borderline | Credit array read/written whole (`threads.rs:648,732`) - #7586 plans a table |

Totals: **6 Violation, 3 Borderline, 24 Payload, 1 dropped.**

## Appendix C - `*_id` columns without a FK (19)

| Column | Type | Class | Next owner |
| --- | --- | --- | --- |
| `collection_exclusions.issue_id` | integer | Missing FK | #7598 |
| `collection_exclusions.origin_thread_id` | integer | Missing FK | #7598 |
| `collection_exclusions.thread_id` | integer | Missing FK | #7598 |
| `events.selected_thread_id` | integer | Missing FK (joined in `activity.rs:378-382,439-447`) | #7598 |
| `reading_abandonment_entries.entry_id` | integer | Missing FK (`custom_cbl_entries`) | #7598 |
| `reading_abandonment_operations.anchor_issue_id` | integer | Missing FK | #7598 |
| `reading_abandonment_operations.list_id` | integer | Missing FK | #7598 |
| `reading_abandonment_targets.issue_id` | integer | Missing FK | #7598 |
| `reading_abandonment_targets.thread_id` | integer | Missing FK | #7598 |
| `queue_exclusion_groups.source_id` | integer | Polymorphic with `source_kind` | #7597 (exclusive arc) |
| `tag_assignments.target_id` | integer | Polymorphic with `target_type` | #7597 (exclusive arc) |
| `reader_history_records.issue_id` | integer | Archive by design (V24 comment) | #7598 decision |
| `reader_history_records.thread_id` | integer | Archive by design (V24 comment) | #7598 decision |
| `reader_history_records.user_id` | integer | Archive by design (V24 comment) | #7598 decision |
| `custom_cbl_replacement_snapshots.user_id` | integer | Snapshot ledger (open decision) | #7592 legacy |
| `custom_cbl_replacement_snapshots.list_id` | integer | Snapshot ledger (open decision) | #7592 legacy |
| `custom_cbl_replacement_snapshots.source_list_id` | integer | Snapshot ledger (open decision) | #7592 legacy |
| `global_cbl_migration_snapshots.user_id` | integer | Snapshot ledger (open decision) | #7592 legacy |
| `series_publication_status.metron_series_id` | bigint | External provider id | `COMMENT 'external-id'` in #7592 |

The V24 archive comment is explicit: "The journal deliberately has no foreign
keys: archived facts must survive deletion of the issue, thread, mapping or
user they describe." That is a deliberate exception, not an accident. The #7598
owner audit resolved it: ids of deleted rows are not kept, so the typed archive
link columns are real `ON DELETE SET NULL` foreign keys that keep the archived
row and drop only the deleted link, and the retired `sessions` link in
`reader_history_events_archive.session_id` is nulled and marked `retired-id`
(#8312).

## Appendix D - FK constraints without a leading index (38; 37 columns)

`threads.next_unread_issue_id` appears twice (two FK constraints).

```text
cbl_adoption_receipts.cbl_source_list_id -> cbl_source_lists(id)
custom_cbl_overlap_decisions.continuing_external_identity_id -> external_identities(id)
custom_cbl_overlap_decisions.waiting_external_identity_id -> external_identities(id)
events.issue_id -> issues(id)
events.thread_id -> threads(id)
global_cbl_definition_conflicts.losing_custom_cbl_list_id -> custom_cbl_lists(id)
global_cbl_definition_conflicts.winning_custom_cbl_list_id -> custom_cbl_lists(id)
global_cbl_definition_entries.external_issue_identity_id -> external_identities(id)
global_cbl_definition_entries.issue_id -> issues(id)
global_cbl_definition_source_links.cbl_source_list_id -> cbl_source_lists(id)
global_cbl_definition_unresolved_references.custom_cbl_list_id -> custom_cbl_lists(id)
global_cbl_definition_unresolved_references.external_issue_identity_id -> external_identities(id)
global_cbl_definition_unresolved_references.external_series_identity_id -> external_identities(id)
global_cbl_definitions.authority_custom_cbl_list_id -> custom_cbl_lists(id)
global_cbl_definitions.authority_user_id -> users(id)
global_cbl_definitions.source_cbl_source_list_id -> cbl_source_lists(id)
global_cbl_personal_state_snapshots.custom_cbl_list_id -> custom_cbl_lists(id)
global_comicvine_issue_mappings.decided_by_user_id -> users(id)
global_comicvine_mapping_conflicts.competing_external_identity_id -> external_identities(id)
global_comicvine_mapping_conflicts.winning_issue_mapping_id -> global_comicvine_issue_mappings(id)
global_comicvine_mapping_conflicts.winning_series_mapping_id -> global_comicvine_series_mappings(id)
global_comicvine_series_mappings.decided_by_user_id -> users(id)
issue_duplicate_reconciliations.canonical_issue_id -> issues(id)
issue_read_operation_items.thread_id -> threads(id)
performance_metrics.user_id -> users(id)
reading_abandonment_operations.queue_exclusion_group_id -> queue_exclusion_groups(id)
reading_abandonment_targets.collection_exclusion_id -> collection_exclusions(id)
reading_order_items.reading_order_id -> reading_orders(id)
reading_order_items.thread_id -> threads(id)
reading_orders.user_id -> users(id)
series_publication_status.external_identity_id -> external_identities(id)
sessions.pending_issue_id -> issues(id)
sessions.pending_thread_id -> threads(id)
thread_release_follows.append_list_id -> custom_cbl_lists(id)
thread_release_follows.external_identity_id -> external_identities(id)
threads.next_unread_issue_id -> issues(id)
threads.next_unread_issue_id -> issues(thread_id, id)
```

Fix owner: #7599.

## Appendix E - Retention

| Table | Retention column | Purge path today | Required |
| --- | --- | --- | --- |
| `snapshots` | `expires_at` NOT NULL | Only `DELETE ... WHERE id = $1` after a successful undo (`undo_apply.rs:474`); expired rows are never swept | Write-time sweep per user (#7588, in flight) |
| `issue_read_operations` | `expires_at` | None found | Write-time sweep or scheduled purge |
| `issue_duplicate_reconciliations` | `expires_at` | None found | Write-time sweep or scheduled purge |
| `password_reset_tokens` | `expires_at` | Only `DELETE ... WHERE user_id = $1` when a new reset is requested (`native/roll-service/src/auth/services.rs:496`); expired unused rows linger | Sweep on write plus lookup ignores expired |
| `revoked_tokens` | `expires_at` | Only user cascade (`V1:4079`) | Sweep expired rows on write or schedule |

#7588 measures the snapshots case: 193 MB total, 18,679 of 19,669 rows expired
(~155 MB), split `session_start` 16,465/16,465 (108 MB), `legacy_full`
1,613/1,613 (45 MB), `delta` 1,591 rows with 601 expired (2.5 MB). Undo reads
only unexpired `delta` rows.

## Consequences

- Every new migration is checked against five rules before merge; the
  pre-merge checklist lives in AGENTS.md.
- Existing debt is explicit and ratcheted: a `legacy:` marker cannot outlive
  its issue.
- Guards are per-module and per-column, not a shared allowlist, so parallel
  lanes do not edit one list.
- The owner still owes one decision: whether write-once payloads may remain
  JSON. Until then they are tracked, not blessed.

## References

- Epic [#7590](https://github.com/JoshCLWren/comic-pile/issues/7590) - database defaults
- [#7575](https://github.com/JoshCLWren/comic-pile/issues/7575) - ComicVine typed tables
- [#7585](https://github.com/JoshCLWren/comic-pile/issues/7585) - metadata_json guard
- [#7587](https://github.com/JoshCLWren/comic-pile/issues/7587) - activity JSON self-join
- [#7588](https://github.com/JoshCLWren/comic-pile/issues/7588) - snapshot purge
- [#7502](https://github.com/JoshCLWren/comic-pile/issues/7502) - creator summaries
- [#7592](https://github.com/JoshCLWren/comic-pile/issues/7592) - schema guard
- [#7593](https://github.com/JoshCLWren/comic-pile/issues/7593) - index-path guard
- [#7594](https://github.com/JoshCLWren/comic-pile/issues/7594),
  [#7595](https://github.com/JoshCLWren/comic-pile/issues/7595),
  [#7596](https://github.com/JoshCLWren/comic-pile/issues/7596),
  [#7597](https://github.com/JoshCLWren/comic-pile/issues/7597),
  [#7598](https://github.com/JoshCLWren/comic-pile/issues/7598),
  [#7599](https://github.com/JoshCLWren/comic-pile/issues/7599) - fix lanes
