# Acceptance Evidence for PR #6648 (Issue #6629)

## A1: Direct navigation to reading orders from any comic reference
**Status**: Verified ✅
**File**: `frontend/src/components/ReadingListReferenceLinks.tsx`
**Evidence**: New component renders one labeled `<Link to="/reading-lists/{listId}">` per Reading List membership, using exact `custom_cbl_lists` ID from boundary projections. Names are informational labels only; duplicate titles keep separate links because deduplication is keyed by ID.
**Test**: `pnpm exec vitest run src/unit/readingListReferences.test.tsx` — 6 passed (covers exact-id href, duplicate titles as separate links, unroutable IDs skipped, keyboard/touch/deep-link routing)

## A2: Figma-independent builder handoff (Design program #6637)
**Status**: Verified ✅
**File**: `docs/e2e-behavior-inventory.yaml` (removed LIST-005)
**Evidence**: The PR removes the LIST-005 behavior (authority relink) as clarified by #6637 — the existing scope remains, no new dependencies added. The deleted `ReadingListAuthoritySection`, `ReadingListDeleteAuthorityLink`, `ReadingPlanAuthorityRecovery` were part of the old authority relink flow.

## A3: Follow exact Reading List ID from Queue/Roll/shared mounts
**Status**: Verified ✅
**Files**: 
- `frontend/src/components/ReadingBoundaryExplanation.tsx` — imports and renders `<ReadingListReferenceLinks references={references} heading="Reading orders" />`
- `frontend/src/utils/recoveryActions.ts` — `readingListIdForBlocker()` uses server's `editor` descriptor (authoritative list_id) instead of first membership fallback
- `frontend/src/utils/readingListReferences.ts` — `readingListReferencesFromBoundary()` collects from `next.issue` and all `blockers.waiting_on` issues
- `frontend/src/components/ReadingListReferenceLinks.tsx` — plain `<Link>` preserves Queue filters, Roll pending offer, reading state; Back/Forward works normally
**Test**: `pnpm exec vitest run src/unit/RecoveryActionLinks.test.tsx` — 16 passed; `pnpm exec vitest run src/unit/ReadingBoundaryExplanation.test.tsx` — 20 passed

## Additional Verification
- **Lint**: `pnpm --dir frontend run lint` — 0 errors (24 pre-existing warnings only)
- **Typecheck**: `pnpm --dir frontend run typecheck` — passes
- **Build**: `pnpm --dir frontend run build` — passes
- **Rust fmt**: `cargo fmt --all --check` — passes
- **Rust prepush**: `bash scripts/check-rust-factory-prepush.sh` — passes
- **File size check**: `python3 scripts/check_file_size.py` — passes (many files shrank)