# Read-only Custom CBL and Reading Plan reconciliation

> **Status: historical Python report harness.** The commands/fixtures below are no
> longer tracked. Use [Reading List runtime](READING_LIST_RUNTIME.md) and the
> native reading-graph/frontier-audit resources for current evidence.
<!-- docs-path-check: historical -->

Reading List engine issue #3660 supplies a census, not a conversion decision. Run from the
repository root with an explicit PostgreSQL asyncpg URL and owner ID:

```bash
uv run python -m scripts.report_custom_cbl_plan_reconciliation \
  --database-url "$CENSUS_DATABASE_URL" --user-id 1 > reconciliation.json
```

Add `--summary` for readable project counts and detailed discrepancy evidence.
The report uses a single repeatable-read, read-only transaction. It never applies
migrations, repairs frontiers, changes reader state, or selects a winning source.
The database must already include the additive Reading List engine list-intent migration.
Treat the output as private reader data; do not publish it in public issue comments.

Pairing requires the durable `reading_plan_sources.custom_cbl_list_id` link.
Matching names and timestamps cannot establish authority. Unpaired projects and
many-to-many source links remain unresolved. JSON includes stable list, entry,
plan, occurrence and source identities, memberships in both directions, position
and lane conflicts, duplicates, raw plan nodes, provenance, checkpoint and
optional/skip evidence, and current list mode/gate/skip fields. Skipped entries
remain in the census. Unknown legacy metadata remains evidence for review.

The Absolute 105/76, Julix 466/464 and JSA 57/58 scenarios are regression fixtures,
not production counts. Producing a report does not authorize conversion; reviewed
manifests and fresh owner approval belong to later Reading List engine issues.

## Global CBL definition reconciliation (native, #6293)

Authenticated endpoint (definition family):

```http
GET /api/v2/globalCblDefinitions/{definition_id}/reconciliation
Authorization: Bearer <token>
```

The report is scoped to the authenticated caller's personal state. It never returns another reader's personal-state snapshot or delta.

Operator procedure (read-only):

1. Authenticate as the reader whose personal state should be audited.
2. Fetch the report for each shared definition to inspect.
3. Confirm `identity_sequence_changed` is `false` and `migrated_ordered_identity_sequence` matches `live_ordered_identity_sequence` for the expected identity keys.
4. Confirm `conflicts` and unresolved entries are understood/empty for the rollout.
5. Confirm `personal_state.has_snapshot` is `true` and `personal_state.difference_count` is `0` (or review each delta by `identity_key`).
6. If a sequence or personal-state delta is reported, treat it as rollout evidence: the report attributes the delta to the definition identity and (for personal state) the authenticated reader only; do not mutate snapshots (they are immutable).

Report fields:

- Definition identity/provenance: `definition_id`, `definition_key`, name/mode, authority, source list/revision/hash.
- `migrated_ordered_identity_sequence` / `live_ordered_identity_sequence`: ordered identity entries (position, identity key, canonical external issue identity, issue id, checkpoint/gate).
- `identity_sequence_changed`: true when identity-level sequence differs.
- `conflicts`: recorded definition conflicts with evidence/reason.
- `adoption_count` and unresolved entries (definition-level and caller-owned unresolved adopter entries).
- `personal_state`: caller-only immutable rollout snapshot comparison by issue identity for read markers, ratings, queue membership/position, dependencies, exclusions, and effective eligibility.

Shipped contract (local Chromium acceptance: `frontend/src/test/global-cbl-shared-definition.spec.ts` against the Docker test stack; it is not part of required CI): a shared definition (source-backed or custom) is discoverable and adoptable without cloning; adopters keep independent participation/progress/eligibility and personal history/skips/overlap choices; authority edits propagate to the shared definition while personal state remains unchanged; unauthorized edits fail; removing one adoption leaves the definition and other adopters intact. Roll, Queue, and Read Now eligibility read the same canonical evaluator for both readers in strict and loose modes.
