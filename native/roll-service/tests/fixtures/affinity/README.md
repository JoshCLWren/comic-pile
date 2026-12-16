# Wolverine #65 affinity regression fixtures

These are frozen test inputs, not runtime data or a production backup. They are
the same existing owner-approved production-derived fixture and raw projection
from #7147, relocated to the test directory expected by #7174. Do not connect
CI to Neon, fetch provider data, add real user identifiers or notes, or write
to the owner's reading/rating history. No changes to production code are made
by the fixture-only PR.

## Full history: wolverine_65_full_affinity.json

Byte-identical to the existing frozen [fixture commit](https://github.com/JoshCLWren/comic-pile/blob/9206e92c19fae11b03e124672da0945911b967f4/docs/fixtures/wolverine-65-full-affinity-20261215.json)
(blob `9be0cce3dd6b48b4838f866120816c71ac194d89`). It contains:

- 3,366 canonical rated issue rows; mean 3.4107248960190137.
  The original population had 3,372 raw rows including the target; four
  duplicate rows folded, one invalid zero rating and the target excluded.
- 11,116 distinct feature identities. Row columns are relative rating time,
  pseudonymized series group, actual rating, and feature dictionary indices.
  Feature names for non-target entities are pseudonymized and absolute
  timestamps shifted. Relative chronology, ties, ratings, and co-occurrence
  remain unchanged. This is pseudonymization, not a guarantee of anonymity.
- 18 distinct target features (six creator-role, nine character, two team,
  one custom tag), all known; 1,349 distinct matching historical issues.
- Independent reference oracle, candidate comparisons, and the source
  extraction query embedded in the JSON. Chronological split: 2,173 / 520 /
  673, with equal-second ties kept together.

The full matrix is **post-canonicalization model input**, not raw DB rows.
Test the actual statistical core with this matrix and the raw loader with the
separate source fixture. It cannot alone prove full source-side normalization
or a real authenticated response. If a full raw DB integration is required,
extract the authorized raw source privately; never connect automated tests to
production. The reference uses retrospective metadata/tags, not a prospective
accuracy guarantee.

| Candidate | Unrounded reference |
| --- | ---: |
| semantic_mean_equal (selected on validation) | 2.980164798304940 |
| combined_mean_ridge | 3.076991949381549 |
| combined_extrema_ridge | 3.027448221871172 |
| creator_mean_ridge | 3.0751290434075753 |

Tolerance: 1e-8. UI: 3.0 / 5, not fallback. The previous 19-feature reference
double-counted Wolverine and is superseded. Prefer a locally confirmed unique
provider alias, then globally unambiguous namespace/name alias, otherwise keep
distinct stable tag identity. Exclude operational tags. The candidate winner
is a frozen reference, not a hardcoded production choice; independently
validate any intentionally different selection policy.

## Raw loader: wolverine_65_raw.json

Exact projection formerly embedded in #7147. Seed into a disposable Postgres
database under a fixture user, with remapped local IDs as needed. Each row has
one confirmed ComicVine issue mapping, read status iff rating is non-null,
and an authoritative rating event at the given epoch seconds (truncated).
Names are keyed by provider ID. The ordered row fields are:

```text
issue_id, issue_number, ComicVine_id, rating_or_null, rated_at_epoch_seconds_or_null,
creator_credits, person_credits, characters, character_credits, teams,
team_credits, story_arcs, story_arc_credits, tags
```

Creator arrays contain [provider_person_id, raw_role_string]; other metadata
arrays contain provider IDs. Reconstruct provider credit objects with names and
roles from the dictionary and retain the actual empty versus populated source
arrays. Tag tuples contain [target_type, tag_id, normalized_name]; deduplicate
shared Thread assignments on insertion while retaining distinct tag IDs.
Do not bypass the real loader using pre-normalized target features.

Eleven rated issues: 2, 3, 3.5, 3, 4, 3, 4, 3.5, 3.5, 3, 2.5
(35 points, mean 35/11), plus unrated Wolverine #65 (issue 1185 / provider
36773). #64 and #65 have empty canonical creator arrays and populated legacy
person credits. With shrinkage 8 and fixed equal-namespace mean pooling:

- Creator-only: 3.155725706260466 ±1e-9, 11 matched issues, 6/6 known roles.
- Combined: 3.1412795111157417 ±1e-9, 11 matched issues,
  17/18 features known with custom x-men kept separately.
  Character pool -0.013406385281385243, team pool -0.0010398098633391702.
- Both display 3.0 / 5. #64 retains 2.5; #65 has no saved rating.
  For target exclusion, add a synthetic target rate event in disposable
  tests only and verify unchanged prediction/evidence.

The small fixture tests source recovery, effective tag assignments and
duplicate votes. It is **not** the full-library model selection fixture.
Both exact fixed-candidate regression tests and independent full-history
model selection tests are required. Test default 3.5 separately on sparse/no
evidence. Do not use the default to conceal this regression.

## Acceptance scope

#7147 repairs raw credit normalization; #7023 owns end-to-end acceptance;
#7025 and #7167–#7174 supply semantic adapters, fitting and verification;
#7024 owns compact automatic half-star display. No issue is completed solely
by committing these fixtures. Production acceptance requires real read-only
authenticated Wolverine #65 evidence and deployed SHA, not a fixture-only
assertion.
