import { computeEntryRequirements } from '../utils/readingListAuthoring'
import { cblSeriesGroupLabel } from '../utils/cblAdoptionPlan'
import type { ReadingListGate, ReadingListMode } from '../services/api-custom-cbl'

/**
 * One entry shown in the before/after replacement review.
 *
 * `comicId` is always the canonical Issue ID (the exact ID the Reading List
 * stores), never a display title or a CBL position.
 * `position` is the one-based reading order position in the original list or
 * source, used to show the expected order outcome in the preview.
 */
export interface ReplaceEntry {
  /** Canonical Issue ID; this is the identity the list write uses. */
  comicId: number
  /** Reader-facing `Series #Number` label. */
  title: string
  /** Whether this entry is currently selected for the replacement. */
  included: boolean
  /** Comic Vine volume group the entry belongs to, when it comes from a CBL source. */
  series_group_id?: string
  /** Series name as the source declares it. */
  series_name?: string
  /** Volume or publication year used to tell same-named runs apart. */
  volume_year?: number | null
  /** Entry already in the owned Reading List but absent from the chosen CBL. */
  manual?: boolean
  /** Entry is part of the CBL source's default selection. */
  defaultIncluded?: boolean
  /** Entry is already saved in the owned Reading List. */
  saved?: boolean
  /** Positional gate to keep when the entry survives the replacement. */
  gate?: ReadingListGate
  /** List-local skip state to keep when the entry survives the replacement. */
  skipped?: boolean
  /** One-based reading order position in the original list or source. */
  position?: number
  /** Exact source issue number, used to tell same-named runs apart. */
  issueNumber?: string
  /** Comic Vine issue identity from the chosen source, when resolved. */
  comicvineIssueId?: string | null
  /** Comic Vine volume identity from the chosen source, when known. */
  comicvineSeriesId?: string | null
  /** Stable source row ID used for per-occurrence entry decisions. */
  cblEntryId?: number
}

/**
 * Guard-aware confirmation for the transactional replacement commit (#6091).
 *
 * `onConfirm` stays ID-only so the current builder flow keeps working; this
 * intent carries the manual-removal consent the v2 commit endpoint requires.
 */
export interface ReplacementConfirmIntent {
  /** Exact canonical Issue IDs in the intended final order. */
  selectedIssueIds: number[]
  /** Saved manual extras the reader explicitly chose to drop. */
  omittedManualIssueIds: number[]
  /** True only after the explicit opt-out confirmation was given. */
  confirmManualRemovals: boolean
}

interface SeriesGroup {
  /** Stable series-group identity from the CBL source. */
  id: string
  /** Reader-facing series label, disambiguated by year when known. */
  label: string
  /** Every after-entry that belongs to this series. */
  entries: ReplaceEntry[]
  /** How many entries in this group are currently selected. */
  selectedCount: number
  /** Tri-state of the series checkbox. */
  state: 'checked' | 'unchecked' | 'indeterminate'
}

interface SplitSeriesGroupsResult {
  groups: SeriesGroup[]
  manual: ReplaceEntry[]
}

interface ReplaceGraphImpact {
  /** Dependencies (`waits on` edges) in the saved list. */
  beforeEdges: number
  /** Dependencies in the reviewed selection. */
  afterEdges: number
  /** Entries that gain at least one wait. */
  newlyBlocked: number
  /** Entries that lose every wait. */
  newlyFreed: number
}

/** Count dependency edges in one positional requirement map. */
function countEdges(requirements: Map<number, number[]>): number {
  let edges = 0
  for (const waitsOn of requirements.values()) edges += waitsOn.length
  return edges
}

/** Collect the Issue IDs that wait on at least one earlier entry. */
function waitingIssueIds(requirements: Map<number, number[]>): Set<number> {
  const waiting = new Set<number>()
  for (const [issueId, waitsOn] of requirements.entries()) {
    if (waitsOn.length > 0) waiting.add(issueId)
  }
  return waiting
}

/**
 * Compute the before/after reading-graph impact of the current selection.
 *
 * The graph is the same positional requirement model the Reading List editor
 * and the Roll evaluator share, so the preview cannot disagree with execution.
 */
export function graphImpact(
  mode: ReadingListMode,
  before: ReplaceEntry[],
  selected: Set<number>,
  after: ReplaceEntry[],
): ReplaceGraphImpact {
  const beforeRequirements = computeEntryRequirements(
    mode,
    before.map((entry) => ({
      issue_id: entry.comicId,
      gate: entry.gate ?? 'none',
      skipped: Boolean(entry.skipped),
    })),
  )
  const afterRequirements = computeEntryRequirements(
    mode,
    after.flatMap((entry) =>
      selected.has(entry.comicId)
        ? [
            {
              issue_id: entry.comicId,
              gate: entry.gate ?? 'none',
              skipped: Boolean(entry.skipped),
            },
          ]
        : [],
    ),
  )
  const beforeWaiting = waitingIssueIds(beforeRequirements)
  const afterWaiting = waitingIssueIds(afterRequirements)
  let newlyBlocked = 0
  for (const issueId of afterWaiting) {
    if (!beforeWaiting.has(issueId)) newlyBlocked += 1
  }
  let newlyFreed = 0
  for (const issueId of beforeWaiting) {
    if (!afterWaiting.has(issueId)) newlyFreed += 1
  }
  return {
    beforeEdges: countEdges(beforeRequirements),
    afterEdges: countEdges(afterRequirements),
    newlyBlocked,
    newlyFreed,
  }
}

/**
 * Split the after-selection into CBL series groups and manual additions.
 *
 * Manual entries (saved list entries not in the chosen CBL) have no series
 * group and are returned separately so they stay as individual checkboxes.
 */
export function splitSeriesGroups(
  after: ReplaceEntry[],
  selected: Set<number>,
): SplitSeriesGroupsResult {
  const groups = new Map<string, ReplaceEntry[]>()
  const manual: ReplaceEntry[] = []

  for (const entry of after) {
    if (entry.series_group_id) {
      const existing = groups.get(entry.series_group_id)
      if (existing) existing.push(entry)
      else groups.set(entry.series_group_id, [entry])
    } else {
      manual.push(entry)
    }
  }

  return {
    groups: Array.from(groups.entries()).map(([id, entries]) => {
      const first = entries[0]!
      const label = first.series_name
        ? cblSeriesGroupLabel(first.series_name, first.volume_year ?? null)
        : id
      const selectedCount = entries.filter((e) => selected.has(e.comicId)).length
      let state: SeriesGroup['state']
      if (selectedCount === 0) state = 'unchecked'
      else if (selectedCount === entries.length) state = 'checked'
      else state = 'indeterminate'
      return { id, label, entries, selectedCount, state }
    }),
    manual,
  }
}
