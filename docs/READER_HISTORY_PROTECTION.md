# Durable reader history protection

Removing a comic changes what a reader sees next. It must not erase what the
reader already did. This is the persistence-boundary contract implemented by
`native/migrate/migrations/V24__reader_history_protection.sql` (#6743;
renumbered from V23 because main claimed V23 for `issue_on_sale_date`).

## Durable history versus operational state

Durable reader facts are never rewritten in place by a normal application
mutation:

- reading, rating and Roll activity in `events`;
- issue and thread identity (number, series, read state at the moment of
  removal);
- exact issue/series identity mappings and metadata corrections;
- bulk read-operation items that record the previous state of a correction.

Ephemeral operational state is not history: sessions, undo snapshots, queue
positions, exclusions, tag assignments and list membership may be replaced or
removed by normal product operations. The events that describe past activity
remain.

## Inventoried mutation paths

| Path | Current-state effect | History outcome |
| --- | --- | --- |
| Thread removal | the HTTP `DELETE /api/v2/threads/{id}` route is retired and unregistered (#6742/#6774: answers `405`, changes nothing); internal paths such as undo restore still delete post-snapshot thread rows (`undo_apply.rs`), cascading issues and events | events, issue identities and thread identity are archived before the cascade removes them |
| Issue removal | the HTTP `DELETE /api/v2/issues/{id}` route is retired the same way (#6742); internal/cascade issue deletion still detaches events via `events.issue_id SET NULL` | the prior event association, issue identity, mappings, corrections and read-operation items are archived |
| Undo restore (`undo_apply.rs`) | may clear event thread/number or remove threads/issues created after the snapshot | prior values and identities are archived; snapshots stay ephemeral |
| Read/rating correction (`issue_service.rs`) | updates the current issue projection | a new `rate`/`issue_unread`/`issue_command` event is appended; the original event is untouched |
| Bulk read/unread (`issue_read_state.rs`) | records an operation and its prior item state, then appends events | operation items are archived if removed; undo appends compensating events |
| Queue exclusion/restore | changes thread queue status only | no event or archive row is written |
| Session/snapshot cleanup | removes ephemeral session and undo rows | events are never pruned; #3230/#5886 retire sessions without resurrecting them |

## Protection

`reader_history_records` is an append-only journal with no foreign keys, so an
archived fact survives deletion of the issue, thread, mapping or user it
describes. Since #7640 (`U1798310287__reader_history_archive_tables.sql`), the
same trigger also writes a typed row into one archive table per source type
(`reader_history_issues`, `reader_history_threads` with child tables for the
blocked id lists and manual credits, `reader_history_events_archive`,
`reader_history_issue_mappings`, `reader_history_series_mappings`, and the
metadata-correction and read-operation-item archives). Reads use those typed
tables; `reader_history_records.row_data` stays the rollback copy for rows
archived before #7657 step 1, but new archive rows no longer fill it. The
column is dropped by the drop issue #7657 step 2. `reader_history_events`
projects the archived activity events from `reader_history_events_archive`.
Triggers copy the pre-mutation row before:

- an `events` row is deleted or its issue/thread association, rating, type,
  number, owner, timestamp or source provenance changes;
- an `issues` or `threads` row is deleted (including cascades);
- an identity mapping is deleted or re-associated;
- a metadata correction or bulk read-operation item is deleted.

The trigger never blocks the original operation. Normal deletes and corrections keep their existing current-state behavior; the archive retains the exact prior identity and rating. Receipt-only
`events.context` updates are not archived.

## Privileged maintenance boundary

The archive triggers are `SECURITY DEFINER`, so the application needs no
`INSERT` privilege on the journal. `reader_history_records` rejects `UPDATE`
and `DELETE` with `restrict_violation` unless the transaction sets:

```sql
SET LOCAL comic_pile.reader_history_maintenance = 'on';
```

`TRUNCATE` is not a row operation and is intentionally outside the guard, so
disposable test databases keep their existing cleanup.

The setting is a guard against accidental rewrites, not a permission check:
any role that can write the journal can set it, and the application currently
connects with such a role. Only an intentional retention migration may set it,
and it must document why archived facts are being removed; ordinary product
code must never set it.
