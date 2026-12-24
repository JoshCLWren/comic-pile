# Event context key inventory

This page lists each place where `native/roll-service/src` reads a key from the JSON column `events.context`. It supports #7602, which moves these keys to typed columns. Migration `U1798099651__event_typed_context_columns.sql` (#7922) adds the columns. No code reads them yet.

Inventory date: 2026-12-24, from `main` at the time of #7922.

## Terms

- **Queried**: the key is in a `WHERE`, `JOIN` or `ORDER BY` clause, or it decides which rows a query keeps. A typed column with an index helps these reads.
- **Read only**: the key is only in the `SELECT` list. The query does not filter on it.
- **Typed column**: the column that #7922 adds for the key.

## Keys that production code queries

| Key | Typed column | Reader files (line) |
|---|---|---|
| `undone_by_snapshot_id` | `undone_by_snapshot_id integer` | `creators.rs` (422), `issue_service.rs` (695), `tag_insights.rs` (153), `reader_stats.rs` (209, 222, 240, 306, 337), `reader_context.rs` (326), `issue_service/card_sql.rs` (24), `creators_v2/library_load.rs` (120, 192), `creators_v2/creators_v2_identity.rs` (254), `creators_v2/affinity_loading/scoped.rs` (51, 177) |
| `dice_command_key` | `dice_command_key text` | `dice_mutation.rs` (193), `reader_stats.rs` (208, 305), `undo_apply.rs` (479) |
| `issue_command_key` | `issue_command_key text` | `issue_service.rs` (624), `reader_stats.rs` (200, 201, as the key that removes duplicate reads), `undo_apply.rs` (481) |
| `undo_of_issue_read_operation` | `undo_of_issue_read_operation bigint` | `reader_stats.rs` (210, 221) |
| `idempotency_key` | `idempotency_key text` | `queue.rs` (739) |
| `roll_offer_key` | `roll_offer_key text` | `roll_offer/write.rs` (94) |
| `source` | `event_source text` | `reading_session_write.rs` (51) |

The unique expression index `ix_events_user_dice_command_key` serves the `dice_command_key` lookup today. The new unique index `ux_events_user_dice_command_key` takes its place when readers move. The old index stays until then.

## Keys that production code reads only

| Key | Reader files (line) | Note |
|---|---|---|
| `shuffled` | `queue.rs` (738) | The value returns with an idempotent shuffle. No typed column. |
| `snoozed_thread_id` | `roll_offer/write.rs` (89) | The value returns with a repeated Roll offer. No typed column. |

## Reads of the whole context object

These reads take the full JSON value. They do not name one key in SQL.

| Reader file (line) | What it does |
|---|---|
| `issue_service.rs` (623) | Returns the stored context of a repeated issue command. |
| `dice_mutation.rs` (191) | Returns the stored context of a repeated dice command. |
| `roll_offer/write.rs` (89) | Returns the stored context of a repeated Roll offer. |
| `reading_session_write.rs` (128) | Reads the newest `reading_mode` event. Rust code then reads `bandwidth`, `intent`, `source` and `suggested`. |
| `reading_graph.rs` (643) | Finds a repair receipt with `context::jsonb @> $2`. The keys are `action`, `prerequisite_id`, `list_id` and `issue_id`. No typed column covers them. |
| `undo_apply.rs` (473) | Writes `undone_by_snapshot_id` into the context of a rating that an undo removes. This is a writer, not a reader. |

## Reads in test code only

Test modules read these keys to check stored rows. They change when the writers change.

| Key | Test files |
|---|---|
| `issue_command_key` | `issue_service.rs` tests, `db.rs` tests, `activity/event_links_tests.rs` |
| `dice_command_key` | `roll_reset.rs` tests, `db.rs` tests, `activity/event_links_tests.rs` |
| `roll_offer_key` | `activity/event_links_tests.rs`, `roll_offer/tests.rs` |
| `source`, `source_roll_event_id` | `issue_service.rs` tests |
| `bandwidth`, `intent`, `source`, `suggested` | `db.rs` tests, `reading_mode/tests.rs`, `reading_mode/durable_mode_tests.rs` |
| `snoozed_thread_id`, `face_landings`, `resolving_face`, `direct_face` | `roll_offer/tests.rs` |

## Recommendation context columns

The Rust service does not read or query `events.recommendation_context` or `events.rolling_recommendation_context`. No SQL in `native/roll-service/src` names either column. The function `project_recommendation_context` in `recommendation_explanation.rs` takes a JSON value from its caller. It does not read these columns. The database defaults epic tracks the owner decision on these write-once columns.

## How to check this list again

```sh
grep -rnE "context\s*(->>|->|#>>|#>)" native/roll-service/src
grep -rnE "context::(text|jsonb)|SELECT context\b" native/roll-service/src
```
