# ADR: Reading Lists are the authority for reading sequence and live Roll eligibility

**Status:** Accepted; implemented on the Rust v2 stack (see status amendments)
**Date:** 2026-10-13  
**Decision owner:** JoshCLWren  
**Supersedes:** [Reading Graph ADR](READING_GRAPH_ADR.md) as the target runtime/storage architecture; [2026-10-12 Roll eligibility contract](roll-eligibility-contract.md) where it requires compiling explicit checkpoint edges or rejects strict list order. At decision time the existing runtime remained in force until the guarded cutover; the current implementation status is recorded in the amendments below.
**Design basis:** Independent Opus architecture review, revised 2026-10-13, and production read-only evidence.  
**Implementation coordination:** [#2366](https://github.com/JoshCLWren/comic-pile/issues/2366). **This ADR is the authority for replacement work; do not extend the retiring Reading Plan compiler.**

**Serving-path review (2026-10-25):** [Roll eligibility serving options](ROLL_ELIGIBILITY_SERVING_OPTIONS.md) compares ways to serve the eligible Issue set. It does not change this decision. A stored frontier stays non-authoritative until that review's measurement gates pass and this ADR is amended.

## Context and decision

ComicPile duplicates reading intent across Custom CBLs, Reading Plans, plan JSON, plan memberships, ContinuityRules, dependency rows and cached Thread flags. Import and plan-save paths compile lossy copies, and obsolete enforced edges can survive later edits. Roll can consequently be blocked by rules no longer visible in the edited list.

**Adopt the Reading List engine:** a reader-owned **Reading List**, the existing issue's natural series position, and stable explicit **Prerequisites** are the only execution inputs. One live evaluator returns the eligibility of the first unread issue in each active Thread. The queue, Roll, list reader, thread page and explanations consume that single answer. **No compilation to dependency edges, generalized continuity runtime, or cached `is_blocked` as authority.**

Existing Custom CBLs become Reading Lists. They are **not regenerated from public sources** and are not discarded in favor of older Reading Plan copies. The user sees their intended sequences, not migration constructs.

## Minimal data contract

- **Issues and Threads:** Keep stable Issue and Thread IDs, `Issue.position`, global read/unread state, ratings, events, identity mappings, queue positions and read history. Derive the frontier from the first unread, non-collection-excluded issue in each Thread ordered by position and ID; a stored `next_unread_issue_id` can be a temporary compatibility projection, never a conflicting authority.
- **Reading Lists:** Evolve `custom_cbl_lists` with `mode = strict | loose` and `custom_cbl_entries` with `gate = none | hold | after_previous`, `skipped` and stable `issue_id`. Keep existing order and source provenance. No third gate type, no multiple-lane runtime, no per-list read state.
- **Prerequisites:** Reader-authored Issue-to-Issue requirements (`origin=reader`) and unknown-historical prerequisites (`origin=NULL`, unknown provenance) participate in canonical execution. Unknown historical prerequisites stay enforced without fabricated reader origins; the official planner preflight produces a fingerprinted receipt for remaining unknown-provenance prerequisites so they can be reviewed without losing enforcement. Generated `origin=converted` rows remain available for audit but have no authority over Reading Lists. A reader can explicitly adopt an existing historical pair through validated prerequisite authoring. Neither list save nor import may generate runtime prerequisites as a side effect.
- **Collection exclusions:** A small durable user-owned exclusion table, targeting an external series/volume identity, a Thread, or an Issue. Do not infer exclusions from mere absence in a list. They survive Thread removal and prevent Roll, CBL import and release sync from adopting or offering deliberately excluded material (e.g., Absolute Flash and Absolute Green Lantern). Only the reader can remove one.
- **List-local skip:** `skipped=true` means only that list ignores this issue; other lists, its Thread, and Roll may still offer it. A globally excluded issue is ignored by every list and skipped as a frontier candidate. The stop-reading-series operation (#6744) instead bypasses an abandoned unread prerequisite node atomically: incoming-to-outgoing ordering and stored provenance are retained, the original dependency row is preserved, and the projected graph is validated before commit.

### Inactive storage rollout

The additive storage slice (#3662) exposes stored mode, gate and skip values in list
responses and preserves them when older clients replace membership. Defaults are
loose, none and false. These fields do not activate eligibility or accept new
authoring intent through the legacy write API; owner-scoped writes, cycle validation
and reorder confirmation belong to #3667. Roll remains on its existing authority
until the guarded adapter and production acceptance stages.

### Modes and loose-list gates

- **Strict:** every remaining entry waits for all earlier remaining entries. At most its first unread remaining entry is available from that list. This fits the Julix Mignolaverse and JLI/JLE reading orders. Warn if the list omits unread issues from a partially represented Thread; do not silently gate omitted material.
- **Loose:** lists express placement; separately progressing series are not blocked by plain adjacent entries. This fits X-Men and Ultimate/Absolute except explicit events and crossover boundaries.
- **`after_previous`:** the gated issue waits for the nearest prior remaining entry in that list to be read. Reordering can change the predecessor and requires a visible “now waits on” confirmation before saving.
- **`hold`:** for the milestone entry at position `p`, require all remaining entries above it to be read. Every remaining entry **below** that milestone stays blocked until all preceding entries **including the milestone** are read. Formal rule: with `u` the earliest unread remaining position, the hold issue is blocked when `u < p`; for a later entry at `q`, with the latest preceding hold at `k < q`, it is blocked when `u <= k`. A hold applies only inside its list.

### Reader-approved overlap decisions

A strict list normally protects its complete included order. When a reader explicitly approves
that one series may continue while another waits, the choice is stored per owned Reading List for
an exact pair of Comic Vine series/volume identities. The continuing volume is no longer gated by
earlier unread entries of the waiting volume through implicit strict order. It still waits for its
own earlier unread entries. The waiting volume keeps its own internal order, and every explicit
`hold`/`after_previous` gate and every prerequisite remains authoritative for both series.

Only the exact pair is relaxed: a same-titled other volume, a third series, another Reading List,
or a missing/ambiguous volume identity keeps full strict order. The choice changes eligibility
only; it never marks a waiting issue read, skips it, or changes global read state. Preview and write
validation must use the same effective relationships.

A list containing the same Issue as another list shares the one global read state. Eligibility is **conjunctive**: any active list blocker or prerequisite blocks an issue. A loose list cannot cancel a strict list. Explain **every** active blocker by named unread issues and its provenance.

### No annual or crossover inference

Where annuals and specials already live in their parent Threads, preserve their `Issue.position`. Where they have their own Threads, preserve identity and curated list placement. A strict list interleaves them automatically. A loose list needs explicit positional gates or existing prerequisites **only if reader intent calls for them**. Issue labels (Annual, Special, Giant-Size) never automatically create blockers. Multi-series crossovers may use ordered `after_previous` entries and explicit stable prerequisites. Starman #55 (Issue **26360**) before All-Star Comics (1999) #1 (Issue **117189**) is a real stable prerequisite, regardless of list edits.

## Execution and validation contract

```python
@dataclass(frozen=True)
class Blocker:
    kind: Literal["strict_order", "hold", "after_previous", "prerequisite"]
    list_id: int | None
    waiting_on_issue_ids: tuple[int, ...]

@dataclass(frozen=True)
class ThreadEligibility:
    thread_id: int
    next_issue_id: int | None
    blockers: tuple[Blocker, ...]

async def load_reading_snapshot(db, user_id) -> ReadingSnapshot: ...
def evaluate(snapshot: ReadingSnapshot) -> dict[int, ThreadEligibility]: ...
```

`evaluate` is deterministic, user-scoped, pure, and shared by Roll/Queue/explanations; dice weighting and queue priority follow eligibility filtering. Mark-read/rate updates Issue state and does not materialize list constraints.

**Global cycle prevention:** Before any edit that can change the execution graph, topologically validate the union of series-order edges, strict-list adjacency, loose `after_previous`, `hold` milestone edges, and explicit prerequisites. Validate all lengths of cycles, including A->B->C->A across three lists and cycles among already read issues. Reject writes with a human-readable cycle path and origins. A prerequisite left stranded by a write is a separate hard error — except an abandoned unread prerequisite node behind a collection exclusion (#6744), which is bypassed instead: incoming-to-outgoing ordering and stored provenance are retained in the projected graph, the stored dependency row is preserved, and the projected graph is still strictly validated before commit. Apply to list CRUD, modes/gates, prerequisites, exclusions, Thread ordering, issue adoption/import, and release sync. Automated writes fail closed with diagnostics. Reordering gated entries requires confirmation of changed waiting-on relationships.

## Guarded replacement, NOT an immediate production instruction

**Phase 0: read-only production census.** Generate durable reports, not inferred cleanup:
1. Every list-versus-plan discrepancy (both directions and ordering), unpaired lists/plans, excludes/skips, provenance and extra lanes.
2. Every derived-vs-stored Thread frontier mismatch, including shell Threads and intervening unread issues.
3. Every *explicitly reader-authored* prerequisite and its current impact, separately from legacy/compiled dependency artifacts that must not block the Reading List engine. Identify missing deliberate prerequisites (e.g., Starman #55 before JSA), cycles, separate-Thread annuals without gates and collection exclusions. No provenance classification requirement for the historical archive.

On 2026-10-13 production, the known baseline included 18 Custom CBLs with 1,055 entries, 24 bad stored frontiers, 1,146 non-`cbl-order` dependencies (780 cross-Thread), and approximately 74,259 inert `cbl-order` rows. These are dated observations, **not** a target count. Absolute Custom CBL has 105 entries while its plan membership has 76; Mignolaverse has 466 vs 464. Do not resolve any difference by `updated_at`, a public source, or an issue title.

**Phase 1: canonical intent + shadow evaluator.** Use each owner's existing lists, explicit mode/gates, intentional exclusions and stable reader prerequisites. Do not copy or reconcile older Reading Plan membership into current lists. Run the pure evaluator in shadow without changing Roll; report both frontier and eligibility divergence and identify any deliberate exceptions still stored only as historical dependencies.

**Phase 2: guarded production reconciliation.** Current owner-authored Reading Lists already hold the intended sequences. Explicitly author only genuinely required independent prerequisites and verified positional gates/exclusions; do not convert all historical edges or require unknown-origin classifications. Keep legacy records as inactive audit data. Preflight and validate every owner's applicable constraints and a full before/after eligibility diff before app-wide activation. Fail closed on invalid canonical graphs, unexpected offers, or unresolved intentional bridges. Production edits require owner authorization, already granted for #3676, and fresh evidence.

**Phase 3: app-wide activation.** One engine applies to every reader using their own lists, natural series positions, exclusions, and explicitly authored prerequisites. Historical/converted edges are never loaded as Reading List engine constraints, so no individual legacy retirement decision is needed. Verify all reader cohorts and named reading examples, then enable the app-wide switch with a rollback boundary and check every user-facing eligibility surface.

**Trust milestone:** Priority real-world workflows (Julix Mignolaverse, JLI/JLE annuals, X-Men crossover, Ultimate/Absolute holds, Starman -> JSA) each pass evaluated “what can I roll next and why?” examples, with 15-20 human-checked offers/blocks per list, no unexplained converted prerequisite blocking a frontier, no excluded title offered/imported, and Roll/Queue/thread/list agreement. All touched frontiers eventually must meet this bar.

**Phase 4: remove superseded machinery.** Only after all lists are activated, archived originals are verified, and two weeks pass without eligibility drift/rollback: remove Reading Plans, plan JSON/membership/source-placement, ContinuityRules, rule compilation, plan adoption, obsolete crossover/reading-order execution, inert generated edges, redundant API/editor surfaces, and finally `is_blocked` and stored frontier as authorities. Retain CBL browser/import, identity reconciliation, release tracking, issues, ratings, queues, Thread/Issue order, and useful read-only explanations. Do not delete Alembic migration history.

## Factory-sized work and authority boundaries

- Split into narrowly testable issues, typically one bounded service, adapter or schema concern with focused tests; avoid a giant “implement the Reading List engine” ticket.
- Read-only census, pure evaluator, validators, non-destructive schema changes, shadow reporting and UI foundations are factory-executable when dependencies are ready.
- **Manual-only:** approving changes to genuine reader intent and exclusions, resolving conflicting authored orders, app-wide production activation and destructive retirement. Do not require manual approval of historical provenance merely to ignore obsolete compiled edges.
- No concurrent factory jobs rewriting the same Roll authority or migration engine. Use explicit sequencing and a single coordinator.
- Do **not** patch the old plan compiler, add checkpoint types, or reintroduce list-adjacency materialization while implementing this ADR.
- The older Reading Graph ADR, canonical Reading Plan PRD and 2026-10-12 eligibility contract describe the **currently deployed/legacy** system until switched; they must not be used to justify new design work contrary to this accepted target.

## Required behavioral regression fixtures

1. **Ordinary Thread:** first unread then next issue; unchanged list save yields identical eligibility.
2. **Julix strict:** only first unread included issue is offered; crossing from Hellboy to Abe Sapien waits for preceding issue; list-local skip does not globally exclude the skipped issue.
3. **JLI/JLE strict:** annual in separate Thread must wait for its curated position, including Annual #2 far later; embedded annual follows `Issue.position` without a gate.
4. **Ultimate/Absolute loose + holds:** series advance independently before `One Year In`; milestone becomes eligible only after all entries above; material below remains blocked **while milestone itself unread**; later `Two Years In` works independently.
5. **X-Men loose crossover:** `after_previous` orders crossover chapters without blocking unrelated series.
6. **Starman/JSA:** source 26360 -> target 117189 persists unchanged under list reorder/delete.
7. **Overlap:** any blocking list or stable prerequisite wins; one read state; cycle through three lists, series order and hold is rejected with explicit path.
8. **Exclusions:** Absolute Flash/Green Lantern unavailable to Roll, import and release sync, survive Thread deletion/reimport; list-local skip never globally hides comics.
9. **Safety:** no annual-label gate inference; full list reconciliation; all 24 frontiers accounted for; class A prerequisites retained; unexpected conversion diff aborts; no explanation-less blocked Roll offers.

## Consequences

**Benefits:** One reader-intent list, no compiler, no ratcheting edges, no double authority, simpler explainability, and a concrete path to deleting roughly 17k–20k obsolete lines after validation.

**Costs:** Guarded production reconciliation, explicit verification of intentional exception prerequisites, global cycle validation, and one app-wide activation. Strict lists intentionally offer at most one next issue within that list. Partial Thread coverage in lists requires a warning rather than a misleading guarantee.

**Rejected:** Retaining the existing Reading Plan graph/compilation, replacing its compiler with another edge compiler, inferring hard annual/crossover rules from labels, rebuilding all reader sequences from external CBLs, and treating an unchanged Roll state at technical cutover as success.

**Explicitly out of scope:** Adding further gate types, a graph database, a general workflow engine, or speculative schema layers.

### Read now selection acceptance

App-wide activation must exercise Queue **Read & Rate** (manual thread selection), not only dice Roll and override. Manual selection records the exact canonical Issue ID and number in its roll event, regardless of cached Thread frontier or blocked flags. Rating must consume that same offered Issue; undo restores its unread state. A successful selection response alone is insufficient acceptance evidence. Session skips and durable snooze backoff remain enforced before offering a manual selection; an explicit current-session unsnooze is recorded durably. Set current issue → rate and prerequisite recovery Read now → rate must also bind the exact canonical Issue, without consulting retired frontier flags or generated dependencies.

## Status / amendments (2026-11-18)

The original text above is preserved as history. Amendments, with citations:

- **Implementation status:** the header "implementation pending" is superseded. The Reading List engine runs on the Rust v2 stack: canonical continuity-plan reader and release metadata (95e0fd8a2, Nov 5), v2 Reading List read/create/delete/reader and atomic owner-scoped replace with predecessor confirmation (172fc7203, dbc689713), retirement of the legacy v1 continuity-plan reader (#4346 / #4710), and removal of the shadowed Python handlers (#5405, #5399, #5402). Coordination issue: #2366.
- **Dependency cycles:** a reading-dependency cycle caused a production outage (P0 #4759). Rust v2 now contains cycles with atomic graph preflight and owner-scoped recovery; CBL previews that contain only a cycle show the loop and a resolve path (#5379 / #5438).
- **Orphaned plans:** plans whose Reading List identity was deleted are recovered by explicit preview and relink (#4684), and deletion of an authoritative list is refused (ddfd1cf13). Empty plans (0 lanes) still open to this recovery screen: open bug #5462.
- **Plan tag inheritance:** plan tags flow to issues through the linked authoritative Reading List, including a plan's sole unread issue (#5265 / #5463).
- **Roll behavior superseded:** the Roll contract is now sessionless and event-derived ([#4405](https://github.com/JoshCLWren/comic-pile/issues/4405), 2026-10-31): die ladder d2-d20, uniform selection, no reading-mode/bandwidth weighting, snooze exclusions before the die bound (#6029). The Reading List engine remains the only automatic-eligibility authority, but it never vetoes manual read/rate of an owned issue. "Read now selection acceptance" below is read in that light. Sessions v1 current and restore-session-start were retired (#4343 / #5442).
- **Reading mode:** the quiz launcher is feature-flagged off (`frontend/src/config/features.ts`, #1945) and removed from the product direction by #4405.
- **Crossovers:** the Crossovers list now redirects into Reading Plans (`/continuity-plans`, `/continuity-plans/events`); whether `/crossovers` and `/cbl-sources` get navigation entries or fold into Reading Lists is open under #5437.
- **Unknown-historical prerequisites:** unknown-provenance prerequisites (`origin=NULL`) remain enforced in canonical execution without fabricated reader origins. The official planner preflight (reading-graph frontier audit) produces a fingerprinted receipt identifying remaining unknown-provenance prerequisites for review.
- **Not verified here:** custom CBL authoring and dependency-group behavior were not re-audited in this pass; no amendment is claimed for them.

The user-facing contract for these flows lives in [docs/manual-qa/](manual-qa/README.md).

### Global CBL definitions and reader participation (#6288, amended by #7227 and #7228)

The shared definition layer (#6287/#6289) keeps one canonical authored
definition per logical CBL in `global_cbl_definitions`; a reader's
participation is their own `custom_cbl_lists` row linked by a
`global_cbl_definition_adoptions` row. The execution decision record
classifies fields exactly once:

- **Shared template:** display name, description, source identity and the
  default mode, ordered comic references, checkpoints, targets and gates for
  a new adoption.
- **Personal execution:** the owner's persisted mode, membership, positions,
  checkpoints, gates, skips and overlap decisions. Read state, ratings,
  queue position, exclusions and progress also stay personal.

A strict list uses authored order even within a series. Inferred series
succession may yield to strict order; requested Thread reorders and explicit
prerequisites do not. This amends the implicit series-edge rule above, not
the requirement to reject a genuine authored cycle.

Adoption maps ordered definition entries to the adopter's own issues via
confirmed external-identity mappings (falling back to an issue the adopter
owns); entries that resolve to neither are recorded as durable
reader-specific pending references in
`global_cbl_definition_unresolved_references` with
`mapping_evidence.scope = 'adopter_participation'`, never dropped and never
silently marked read. Adoption creates only the caller's participation: it
never marks issues read or unread, changes ratings, resets a queue, or
edits another reader's graph. Removing an adoption deletes only that
reader's participation list (cascading its entries, decisions, and pending
references); the definition and other readers are unchanged.

Definition edits require the definition authority and an
`expected_revision` matching the revision last read (stale reads fail
with 409; non-authorities fail with 403). The edit transaction locks the
definition and changes only the template. Existing participations are not
rebuilt, even for the template authority. Personal updates, explicit source
replacements, undo and new adoptions validate the affected reader's graph
before commit. See the [cutover gate](READING_LIST_RUNTIME.md) before deployment.

### Source-backed definition identity (#7111)

A source-backed shared definition is identified by the catalog source and its
authored entry sequence:
`source_list:<cbl_source_list_id>:<md5(ordered catalog entry identities)>`.
Catalog entry identity is the entry's external issue identity, falling back to
its stored series/issue/year tuple while no identity exists. Reader mode,
selected subset, exclusions, holds and progress belong to the adoption and
never enter the shared key, so two readers of one catalog revision converge on
one definition even when their personal adaptations differ. Definition entries
mirror catalog identities and carry no reader-local issue id; catalog entries
without an external issue identity are retained as shared unresolved evidence
in `global_cbl_definition_unresolved_references` instead of being dropped. The
definition's template mode default is deterministically `strict` rather than
whichever reader adopted first.

Linking is lazy at adoption time. The catalog was imported at commit
`310f3a19d8347fc29a936c38fb1531200b1554b4` with 1,714 list files and 338,585
entries ([catalog migration](CBL_CATALOG_DATA_MIGRATION.md)). Rebuilding every
existing definition at ingestion time would have to re-point adoptions that
readers already hold, and no forced backfill can preserve both those links and
the personal adaptations attached to them. Existing definitions and adoptions
are therefore never re-pointed or backfilled: a catalog revision creates a new
definition for new adopters while earlier adopters keep the definition they
first adopted, and an explicit version-guarded update stays on that original
link. Personal selections, exclusions, overlap decisions, gates and holds stay
on each reader's own Reading List.
