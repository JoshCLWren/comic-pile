# Comic facts from many sources (design)

**Status:** Approved by the owner 2026-12-29 ("Approve and build"). Design for [#8018](https://github.com/JoshCLWren/comic-pile/issues/8018) (part of #7575, supersedes the "ComicVine stays the main source" fact rule in #7806)  
**Date:** 2026-12-26  
**Owner decision:** JoshCLWren (2026-12-24) - "The tables shouldn't always need a comicvine id since that implies comicvine is always right and the only source. We've failed if we made it too dependent on one source." Metadata has **sources, not a source**; it is polymorphic. Only admins change metadata. No personal metadata.

This is the one-page design the issue requests. No code. The build is tracked in #8265-#8271.

## Goals / non-goals

- Goal: one shared, source-attributed fact model for comic/series metadata (creators, characters, teams, story arcs, and the same shape for later fact kinds) with our own ids and no dependence on any single provider.
- Goal: metadata is stored once and shared by every reader; only admins change it; no per-reader metadata copies.
- Non-goal: moving reader-owned tags, ratings, reading order, or progress. Those stay private and unchanged.
- Non-goal: automatic name merging, a new approval queue, or a personal-metadata feature.

## Data model (our ids, real FKs, no JSON)

All new tables follow [DATABASE_DEFAULTS_ADR.md](DATABASE_DEFAULTS_ADR.md): no queryable JSON/id lists, every `*_id` is a real FK with explicit `ON DELETE`, every FK is indexed on the leading column(s), reader paths are index-path (`enable_seqscan = off`), and growing tables have retention/ownership rules. Polymorphic references use an exclusive arc of real nullable FK columns plus `CHECK (num_nonnulls(...) = 1)` (ADR #7591 / R2). No `target_type` + `target_id`, no JSON.

### `entities` (one row per thing, our id)

| column | type / constraint |
| --- | --- |
| `id` | `bigint` PK (identity) |
| `kind` | `entity_kind` enum (`person`, `character`, `team`, `story_arc`, `location`; extendable by migration, not by a new table set) |
| `display_name` | `text NOT NULL` (trimmed, non-empty) |
| `normalized_name` | `text NOT NULL` (lower/trimmed, for lookup/review only - never a merge key) |
| `created_at`, `updated_at` | `timestamptz NOT NULL` |

Indexes: PK; `(kind, normalized_name)` for review/lookup (not unique). A name alone never merges two rows; ambiguous names (e.g. "Ace", 1,135 today) stay as separate `entities` rows until an admin links them via source ids / review.

### `entity_source_ids` (which provider id means that entity; zero, one, or many)

| column | type / constraint |
| --- | --- |
| `id` | `bigint` PK |
| `entity_id` | `bigint NOT NULL REFERENCES entities(id) ON DELETE CASCADE` |
| `source_kind` | `metadata_source_kind` enum (`comicvine`, `gcd`, `metron`, `file_scan`, `admin`) — this table stores provider/file-scan source identities, so its rows use `comicvine`, `gcd`, `metron`, or `file_scan`; admin-created entities have no `entity_source_ids` row (`source_kind='admin'` is not a valid row in this table). |
| `comicvine_entity_kind` / `comicvine_entity_id` | nullable; FK to `comicvine_entities(kind, comicvine_id)` when present |
| `gcd_entity_kind` / `gcd_entity_id` | nullable; real FK to GCD feed entity table(s) when present (same exclusive-arc shape as ComicVine; added with the GCD feed) |
| `metron_entity_kind` / `metron_entity_id` | nullable; real FK to Metron feed entity table(s) when present |
| `external_ref` | `text` nullable, for `file_scan` and for sources without a local feed entity table (including GCD today); only valid for source kinds that declare it |
| `source_record_id` | `text` nullable provider-native record id (opaque) |
| `last_seen_at` | `timestamptz NOT NULL` |
| `created_by_user_id` | `integer NULL REFERENCES users(id) ON DELETE SET NULL` (set for admin/manual links) |

Constraints/indexes: exclusive arc enforces exactly one source payload per row via `CHECK` + `num_nonnulls`: `comicvine` sets the `comicvine_*` pair; `metron` sets the `metron_*` pair when a Metron feed entity table exists; `gcd` sets the `gcd_*` pair when a GCD feed entity table exists, or sets `external_ref` when no local GCD feed entity table exists (the current case, e.g. a GCD creator/character key carried by tags or `comicpile_tags.py`); `file_scan` sets `external_ref`. No other column is set for that row. Unique per source identity (`UNIQUE (source_kind, comicvine_entity_kind, comicvine_entity_id)` where comicvine; equivalent partial/arc uniques per source, including `UNIQUE (source_kind, external_ref)` for ref-based kinds) so one provider id maps to one entity. Index `entity_id`. An entity may have zero source ids (admin-created) or many (same real-world entity confirmed across sources). <!-- docs-path-check: ignore -->

### `facts` (each fact once)

A fact is "this subject has this entity in this role/kind". It is stored once, no matter how many sources assert it.

| column | type / constraint |
| --- | --- |
| `id` | `bigint` PK |
| `subject_catalog_issue_id` | `bigint NULL REFERENCES catalog_issues(id) ON DELETE CASCADE` |
| `subject_catalog_series_id` | `bigint NULL REFERENCES catalog_series(id) ON DELETE CASCADE` |
| `subject_reading_list_id` / `subject_collected_edition_id` | nullable FKs reserved for later subject kinds (real FK columns, added when those subjects exist; the arc CHECK is extended in the same migration) |
| `entity_id` | `bigint NOT NULL REFERENCES entities(id) ON DELETE RESTRICT` |
| `role` | `text NULL` (trimmed/lowercased; NULL for non-role kinds such as character/team/arc membership; same normalization rule as today) |
| `fact_kind` | `fact_kind` enum (`credit`, `character`, `team`, `story_arc`, `location`; role required only where defined) |
| `created_at` | `timestamptz NOT NULL` |

Constraints/indexes: subject exclusive arc `CHECK (num_nonnulls(subject_catalog_issue_id, subject_catalog_series_id, /* future subject fks */) = 1)`. Uniqueness is the fact identity: `UNIQUE (subject_catalog_issue_id, subject_catalog_series_id, /* future */ , entity_id, fact_kind, COALESCE(role, ''))` (implemented as partial unique indexes per subject column so NULLs do not collide). Indexes on each subject FK column (R3) and on `entity_id`. `ON DELETE CASCADE` on subject FKs means a removed catalog row removes its facts; `RESTRICT` on `entity_id` prevents dropping an entity still referenced by a fact.

### `fact_sources` (many rows per fact: every source that says it)

| column | type / constraint |
| --- | --- |
| `id` | `bigint` PK |
| `fact_id` | `bigint NOT NULL REFERENCES facts(id) ON DELETE CASCADE` |
| `source_kind` | `metadata_source_kind` NOT NULL |
| `comicvine_issue_external_identity_id` | `integer NULL REFERENCES external_identities(id) ON DELETE CASCADE` (the ComicVine feed row that asserted an issue fact) |
| `comicvine_series_external_identity_id` | `integer NULL REFERENCES external_identities(id) ON DELETE CASCADE` (the ComicVine feed row that asserted a series fact; only one of issue/series origin is set per row) |
| `gcd_source_ref` | `text` nullable origin of a GCD assertion (the GCD record key, e.g. a `metron_issue_facts.gcd_issue_key` value or a tag-carried GCD key). No local GCD feed table exists today, so GCD uses a text ref rather than a feed-row FK; when a GCD feed table is added, a migration may add a `gcd_source_row_id` FK as an alternative origin and backfill. |
| `metron_source_row_id` | nullable real FK to the source's own Metron feed row(s) (when present) |
| `file_scan_ref` | `text` nullable origin of a `file_scan` row |
| `admin_user_id` | `integer NULL REFERENCES users(id) ON DELETE SET NULL` (the actor of an admin row. It is **not** an origin column) |
| `source_record_ref` | `text` nullable stable provider record key. `NOT NULL` on each row that is not an admin row (the writer copies the key from the feed record or from the text origin ref) |
| `last_seen_at` | `timestamptz NOT NULL` |
| `is_correction` | `boolean NOT NULL DEFAULT false` (admin correction/hide marker; see Corrections) |
| `target_source_kind` | `metadata_source_kind` nullable (correction rows only: the source whose assertion is wrong) |
| `target_record_ref` | `text` nullable (correction rows only: the provider record key of the wrong assertion) |
| `note` | `text NULL` (admin reason; optional) |

Constraints/indexes:

- Origin rule. A row with `source_kind = 'admin'` has no origin column: the source kind is the origin. All origin columns (`comicvine_issue_external_identity_id`, `comicvine_series_external_identity_id`, `gcd_source_ref`, `metron_source_row_id`, `file_scan_ref`) are `NULL` on that row. Every other row has exactly one origin column, and that column agrees with `source_kind`: `comicvine` uses one of the two ComicVine feed-row FKs (issue or series, never both), `metron` uses `metron_source_row_id` (a real FK to a Metron feed row), `gcd` uses `gcd_source_ref` (the GCD record key text ref; no local GCD feed table exists today, so a feed-row FK is not possible until a GCD feed table is added by migration), and `file_scan` uses `file_scan_ref`. A `CHECK` enforces this. A user delete sets `admin_user_id` to `NULL` and the row stays valid, so `purge_account` does not fail.
- `UNIQUE` per fact and origin, so a source asserts a fact once. `last_seen_at` updates on re-seen. A partial unique index allows one plain admin assertion per fact.
- Index `fact_id` and each origin column.
- Retention. A feed row delete removes its support rows (`CASCADE`). An admin can remove an assertion. Facts do not expire with time.

**Correction rows (`is_correction = true`) are durable.** A correction is an admin row, so no feed delete removes it. It does not point at a feed row. It copies its target into `target_source_kind` and `target_record_ref`:

- Both set: suppress only the assertion of that source record. A later import that adds the same record again stays suppressed.
- Both `NULL`: hide the whole fact, from every source.

A `CHECK` allows these two columns only on correction rows, with both set or both `NULL`. Partial unique indexes allow one correction per fact and target, and one whole-fact hide per fact. Only an explicit admin undo removes a correction.

A fact is visible when no whole-fact hide exists and at least one supporting row is not suppressed. A supporting row is a row with `is_correction = false`. The write transaction that removes the last source row also deletes the fact, **unless** an `admin` row remains (`source_kind = 'admin'`). Thus admin facts and corrected facts stay.

### `catalog_issue_external_identities` / `catalog_series_external_identities` (shared comic/series-to-provider links)

A shared, non-per-reader many-to-many link from a catalog issue or series to one or more provider identities. `catalog_issues.canonical_external_identity_id` holds only one canonical identity; this table holds every confirmed link (ComicVine, GCD, etc.) so a comic or series can carry facts from any source even without a canonical link. This is the replacement for the per-reader `issue_external_identity_mappings` and `thread_external_series_mappings` tables — confirmed-link writes go here (shared, admin-owned), not to per-user rows.

| table | column | type / constraint |
| --- | --- | --- |
| `catalog_issue_external_identities` | `catalog_issue_id` | `bigint NOT NULL REFERENCES catalog_issues(id) ON DELETE CASCADE` |
| | `external_identity_id` | `integer NOT NULL REFERENCES external_identities(id) ON DELETE CASCADE` |
| | UNIQUE (`catalog_issue_id`, `external_identity_id`) |
| `catalog_series_external_identities` | `catalog_series_id` | `bigint NOT NULL REFERENCES catalog_series(id) ON DELETE CASCADE` |
| | `external_identity_id` | `integer NOT NULL REFERENCES external_identities(id) ON DELETE CASCADE` |
| | UNIQUE (`catalog_series_id`, `external_identity_id`) |

Each link table also has an index on `external_identity_id`.

### `catalog_field_corrections` (shared field-level corrections, no entity needed)

Field-level corrections change any provider field by name (e.g. title, date) on a catalog subject. They are not `facts` — a `fact_sources` row requires an `entity_id` and the fact kinds are credit, character, team, story arc and location, so a bare field value has no place there. This shared, admin-owned table holds them keyed by catalog subject plus field name.

| column | type / constraint |
| --- | --- |
| `id` | `bigint` PK |
| `subject_catalog_issue_id` | `bigint NULL REFERENCES catalog_issues(id) ON DELETE CASCADE` |
| `subject_catalog_series_id` | `bigint NULL REFERENCES catalog_series(id) ON DELETE CASCADE` |
| `field_name` | `text NOT NULL` (trimmed/lowercased, e.g. `title`, `onsale_date`) |
| `canonical_value` | `text NOT NULL` (trimmed, the corrected value) |
| `source_kind` | `metadata_source_kind` NOT NULL (`admin` or a named external ref) |
| `source_record_ref` | `text` nullable opaque provider record id |
| `created_by_user_id` | `integer NULL REFERENCES users(id) ON DELETE SET NULL` (actor) |
| `created_at` | `timestamptz NOT NULL` |
| Constraints | subject exclusive arc `CHECK (num_nonnulls(subject_catalog_issue_id, subject_catalog_series_id) = 1)`; UNIQUE (`subject_*`, `field_name`, `source_kind`) |

## Semantics

- **Sources, not a source.** ComicVine and GCD both crediting Dave Stewart as colorist = one `facts` row + two `fact_sources` rows. Disagreeing sources are both shown, each attributed. Agreement is rendered as one fact listing all its sources.
- **Source removal.** When a source stops asserting a fact, delete only that source's `fact_sources` row (keyed by its own feed row FK or text origin ref). The fact remains while any other source still supports it. When the last supporting source row is removed, delete the fact in the same transaction (unless an admin `fact_sources` row exists).
- **Corrections always win.** An admin correction is a `fact_sources` row with `source_kind='admin', is_correction=true`. It names one wrong source record, or it hides the whole fact. The shared query excludes a fact (or a specific wrong assertion) that has an active admin correction; corrections are shown as "corrected by admin" with actor/time, never silently dropped. Corrections are per-fact (shared), not per-reader. If a provider later clears and re-adds the same wrong assertion, the correction stays active and the reasserted assertion remains suppressed until an admin explicitly retracts the correction; the reasserted source row is retained for audit but does not reappear.
- **No personal versions.** No per-reader correction, no approval queue, no user metadata shadow tables. Reader-owned tags/ratings/reading order/progress are not metadata and remain private.

## How facts get in

1. **Provider feeds (ComicVine, Metron, later GCD).** Keep `comicvine_*` (and future `metron_*`/`gcd_*`) as feed tables filled by their own importers. Feed importers upsert only their own feed rows and then upsert `entity_source_ids` + `facts` + `fact_sources` for the facts they assert; they never delete another source's `fact_sources`. ComicVine refresh becomes "upsert this source's rows and delete only this source's stale `fact_sources` for facts it no longer asserts" - never "delete and rebuild the comic's facts". GCD has no local feed table today, so GCD-only facts (including tag-carried GCD facts and `comicpile_tags.py` ingest) are asserted with `source_kind='gcd'` using `gcd_source_ref` / `source_record_ref` text keys until a GCD feed table exists. <!-- docs-path-check: ignore -->
2. **Admin API (shared).** Add an admin-only write API that creates/links entities and adds/removes facts with an explicit source (`admin` or a named external source ref) in one transaction, recording `created_by_user_id`/actor and writing an audit event. Bulk routes never take a user id; they act on shared catalog subjects.
3. **comic-ripper / `comicpile_tags.py`.** `comicpile_tags.py` (comic-ripper) currently writes tags; it must switch to the admin/facts API (or a dedicated admin ingest endpoint) that writes `fact_sources` with `source_kind='gcd'` (or `file_scan` as appropriate) and real source refs. Until it switches, new GCD facts would keep appearing as tags - the migration plan includes cutting it over before retiring tag-carried GCD facts. <!-- docs-path-check: ignore -->
4. **File scan / other sources.** Same path as (2): assert facts with a source kind; no new table set.

**Bulk ingest contracts (comic-ripper cutover).** The comic-ripper / `comicpile_tags.py` cutover needs three API surfaces on the admin ingest endpoint before it can stop writing tags: (a) a paged read for missing facts — list catalog subjects without a shared fact for a given source kind, paged, so the ripper finds its work; (b) a bulk readback of existing facts/tags — return the current shared facts plus tag-carried facts for a subject so the ripper can verify what's already present; (c) a replay-safe bulk write with per-row outcomes — accept a batch of fact assertions, write each idempotently in one set-based transaction, and return per-row success/skip/conflict outcomes so a partial failure can be replayed without duplicating facts. Child issue 1 defines these routes (or names existing routes that fulfill them); exact request/response shapes remain follow-up work. <!-- docs-path-check: ignore -->

All write paths are owner-scoped to admins (see Authz) and run as set-based transactions (no per-user loops; metadata is shared).

## Subjects: comics with no provider link

Today `catalog_issues.canonical_external_identity_id` and `catalog_series.canonical_external_identity_id` are `NOT NULL`+unique FKs to `external_identities`, so a catalog row cannot exist without one provider identity. Design change (child issue, migration required):

- Make `canonical_external_identity_id` nullable on `catalog_issues` and `catalog_series` (keep the FK `ON DELETE RESTRICT/SET NULL` decision explicit in the migration; prefer `SET NULL` so a removed external identity does not delete the catalog subject) and keep uniqueness only for non-null values (`UNIQUE` allows multiple NULLs in Postgres; alternatively a partial unique index on non-null). 
- A catalog issue/series may be created with our own id and no provider link (manual/admin/GCD-only). Provider links remain attachable via `external_identities`/mapping tables; adding a link never becomes a prerequisite for facts.
- `facts.subject_catalog_issue_id` / `subject_catalog_series_id` attach to the catalog subject (our id). This is what lets a comic with no ComicVine link carry facts. User `issues` already point at `catalog_issues` via nullable `catalog_issue_id`; no per-reader metadata column is added.

## Authz and audit (who can change what)

- **One flag.** Keep `users.is_admin` as the single metadata-edit authority and retire `users.can_edit_comicvine` (replace reads with `is_admin`; drop the column in the migration that removes the old edit surfaces). One source of truth.
- **Admin only.** Every metadata write route (fact/entity/source/correction/import/refresh) requires admin; non-admin gets `403` (with a test) and no edit controls render on their screens. Bulk routes never take a user id.
- **No per-reader metadata.** Nothing loops over users; a bulk/admin write changes a shared fact once and every reader sees it.
- **Audit / undo.** Every shared change records actor (`created_by_user_id` / audit row with user id), timestamp, before/after source rows, and reason; corrections are reversible by an admin (retract the correction source row) with the same audit trail. (Use the existing durable-event/audit conventions; no JSON query surface.)

## Per-reader metadata stored today (to retire)

| location | what it stores per reader | retirement |
| --- | --- | --- |
| `issue_metadata_corrections` (issue_id -> user-owned issue, `user_id`/owner via issue) | per-user metadata correction payload (field_name, canonical_value for any provider field such as title or date) | replace with shared admin field corrections (`catalog_field_corrections`) keyed by catalog subject id + field_name + source ref; migrate any admin-worthy corrections, then drop |
| tag assignments used as metadata proxies (`writer:`, `character:`, etc. per user thread/issue via tags) | per-reader copied metadata facts (~178k rows) | replaced by shared `facts`; delete only after name-by-name comparison finds nothing missing (child issue 3) |
| `issue_external_identity_mappings` | per-user confirmed issue -> external identity links (ComicVine); live writes in `catalog_commit/confirmed_links.rs` | redirect confirmed-link writes to shared `catalog_issue_external_identities`, migrate curatable links, then drop | <!-- docs-path-check: ignore -->
| `thread_external_series_mappings` | per-user confirmed series -> external identity links; live writes in `catalog_commit/confirmed_links.rs` (`confirmed_links::persist`) | same replacement path as issue mappings (to `catalog_series_external_identities`); stop per-user writes once the shared helper serves reads, then drop | <!-- docs-path-check: ignore -->
| `mapping_conflict_facts` | per-user personal-vs-global mapping conflict snapshots (`user_id` FK) | fold the #6521/#6522 mapping-evidence and conflict resolutions into shared entity links and admin corrections, then drop |
| manual creator credits (#7776: `thread_manual_credits` + normalized dual-write tables) | per-thread manual creator credits read via `thread_manual_credits_json` | move credits to shared `facts`/`entity_source_ids` with `source_kind='admin'`, then drop `thread_manual_credits` |
| `reading_order_*`/progress/rating/snooze (`thread_snoozes`, positions, read state) | reader state, **not metadata** | keep (private) |
| reader-created tags (non-`kind:` metadata tags) | reader organization, **not provider metadata** | keep (private) |

(Child issue 1 inventories the exact columns with a query in the migration PR; this list is the design contract. #6521/#6522 mapping-evidence work is folded into the shared entity-link/correction replacement path above.)

## Screens / read paths that touch `comicvine_*` today (move over without a second rewrite)

Current readers (from code refs): `creators.rs` / `native/roll-service/src/creators_v2/creator_credits.rs`, `library_search.rs` + `native/roll-service/src/library_search/sql.rs`, `issue_cover.rs`, `blocked_state.rs`, `reading_snapshot_sql/*`, `stop_reading_support.rs`, `issue_alias_offers.rs`, `issue_identity.rs`, `custom_cbl.rs`, `native/roll-service/src/option_inputs/compact/sql.rs`, `comicvine_normalize` (feed) and the `comicvine_*` tables/migrations.

Plan to avoid a second rewrite per screen:
1. **One shared read model.** Introduce a single shared query/view-layer function (Rust db helper) "facts for subject/catalog issue (and series)" that returns entities+roles+all source attributions from `facts`/`fact_sources`/`entities`/`entity_source_ids`. It joins through `catalog_issues` -> subject facts (and series facts) and is the only reader-path entry point. The same helper applies `catalog_field_corrections` to the fields of the comic and the series.
2. **Roll rating screen first** (child issue 2), then comic details, Library search, Creators, Roll filters move to that helper. Each screen switches its data source, not its UX contract.
3. **Feed stays, readers leave.** `comicvine_*` remain feed tables; `comicvine_normalize` stops being the reader source of truth and only maintains feed + fact_sources. Once all readers use the shared helper and GCD tags are migrated, drop the direct `comicvine_*` reads and then retire the copied metadata tags (child issue 3).
4. **No per-screen second rewrite** because the subject key is the catalog issue/series id (our id) and the helper's shape is stable; adding a source kind only adds `fact_sources` rows/feed mapping, not a new reader query.

## Corrections and unclear names

- **Unclear names.** No automatic merge by display name. Ambiguous names go to an admin review queue/table (`entity_merge_reviews` or equivalent, real FKs: candidate entity ids + source evidence refs, status) populated by import when normalized names collide across distinct provider ids; an admin resolves by linking source ids to one entity or confirming distinct entities. Until resolved, both entities exist and each keeps its own sourced facts. Tag facts that carry only a name (no provider id) are filled by matching the tag name to an existing entity row under admin review; the fill never merges by name alone and never creates an entity from a tag name without an admin link decision.
- **Wrong fact.** Admin adds a correction `fact_sources` row (`is_correction=true`, actor recorded) that hides the wrong assertion/fact from the shared query; the underlying source row is kept for audit. If a provider later fixes it, the correction remains until an admin retracts it (correction wins).

## Credit / licensing

- Every fact renders all its sources by name (e.g. "ComicVine", "Grand Comics Database", "Metron", "Admin", "File scan") using `fact_sources.source_kind` + source record ref.
- Before importing/displaying GCD-sourced facts, confirm the Grand Comics Database (comics.org) data-use terms: its FAQ asks for attribution and a link back from any end use, and identifies CC BY-SA 4.0 except where noted. Name GCD as `CC BY-SA 4.0 (except where noted)` in the source-kind metadata/constants, render the required credit string with a linked attribution back to comics.org wherever GCD data appears in the UI footer/detail, and keep any dataset-specific exception check for implementation (do not ship GCD data without the required attribution).

## Acceptance mapping

- Comic with no ComicVine link can have facts: catalog subject exists without `canonical_external_identity_id`; facts attach to catalog subject id.
- GCD-only fact survives ComicVine refresh: refresh only mutates ComicVine `fact_sources`; fact remains while GCD source row exists.
- Admin bulk write changes a fact once, every reader sees it; work independent of account count: shared tables, no per-user loop, no user id on bulk routes.
- Non-admin cannot change metadata: admin-only routes + 403 test + no edit controls.
- No per-reader metadata table remains (list above retired).
- Every fact lists all sources; two agreeing sources = one fact. Removing one source leaves fact if another supports it.
- Fact can be about a series as well as a comic (subject exclusive arc) with real FKs.
- All facts now held only in tags are in new tables or on a named review list (child issues 1+3).

## Child issues (file after Josh reads this design)

1. Tables + fill from `comicvine_*` and from GCD facts now in tags, marked with their source; add admin ingest/API; cut `comicpile_tags.py` over. <!-- docs-path-check: ignore -->
2. One shared query for a comic's facts; switch Roll rating screen first, then comic details, Library, Creators, Roll filters.
3. Delete character/team/arc tags after a name-by-name comparison finds nothing missing.
