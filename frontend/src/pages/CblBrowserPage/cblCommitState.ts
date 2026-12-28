import type { CBLAdoptionPreview } from '../../services/api-cbl-sources'
import type { ReadingGraphPreview } from '../../services/api-reading-graph'
import { adoptionErrorMessage as errorMessage } from '../../utils/cblAdoptionErrors'
import { countPhraseWithArticle } from '../../utils/countPhraseWithArticle'
import { hasGenuineOverlap } from '../../utils/readingGraphOverlaps'

interface CblCommitErrorInput {
  staleReview: boolean
  hasSavedAttempt: boolean
  commitMissingListId: boolean
  mutationError: Error | null
  /** The failed commit belongs to the source on screen. */
  commitIsForViewedSource: boolean
}

/** Reader-facing copy for the most important reason the last Add did not finish. */
export function cblCommitError(input: CblCommitErrorInput): string | null {
  return input.staleReview
    ? 'This source or its Reading List changed after you reviewed it. Refresh the preview before adding it again.'
    : input.hasSavedAttempt && !input.commitMissingListId
      ? 'This save may already have succeeded. Retry the original choices to open the saved list or complete the save. Later edits are not included.'
      : input.commitMissingListId
        ? 'ComicPile completed the save but did not return the Reading List ID. Find it under Reading Lists before trying again.'
        : input.mutationError && input.commitIsForViewedSource
        ? errorMessage(input.mutationError, 'Unable to complete this shared reading list.')
        : null
}

interface CblCommitStateInput {
  preview: CBLAdoptionPreview | null
  graph: ReadingGraphPreview | null
  /** A source-linked Reading List already exists for the opened source. */
  ownedLinked: boolean
  ownedListPending: boolean
  ownedListError: boolean
  isPreviewing: boolean
  isCommitting: boolean
  staleReview: boolean
  hasSavedAttempt: boolean
  graphUnavailable: boolean
  graphLoading: boolean
  graphCycleErrorCount: number
  pendingOverlapCount: number
}

/**
 * Derive what the Add action may do for the opened source and the summary
 * lines that explain it.
 */
export function cblCommitState(input: CblCommitStateInput) {
  const { preview, graph, ownedLinked, isPreviewing, staleReview, graphUnavailable, graphLoading } = input
  const summary = preview?.summary
  // `unresolved_count` and `awaiting_opt_in_count` are disjoint: the projection
  // moves a skipped entry into `excluded_count`, so subtracting exclusions here
  // would undercount the remaining attention entries.
  const needsAttentionCount =
    (summary?.unresolved_count ?? 0) + (summary?.awaiting_opt_in_count ?? 0)
  const overlapNotice = !ownedLinked && hasGenuineOverlap(graph)
    ? 'Overlap answers only change this preview. To change Roll, set your overlap choices on the saved Reading List.'
    : null
  const linkedOverlap = ownedLinked && hasGenuineOverlap(graph)
  const linkedBlock = ownedLinked && graphUnavailable
    ? 'Retry the reading graph before updating your saved Reading List.'
    : linkedOverlap && input.pendingOverlapCount
      ? 'Review overlapping series on your saved Reading List before updating this source.'
      : null
  const commitBlockedReason = linkedBlock ?? (isPreviewing
    ? 'Wait for the preview to finish.'
    : !preview
      ? 'Preview this source before adding it.'
      : staleReview
        ? 'Refresh the preview before adding it.'
        : needsAttentionCount > 0
          ? `${countPhraseWithArticle(needsAttentionCount, 'entry still needs', 'entries still need')} attention before this source can be added.`
          : ownedLinked && input.ownedListPending
            ? 'Checking the linked Reading List…'
            : ownedLinked && input.ownedListError
              ? 'Check the linked Reading List before updating it.'
              : input.graphCycleErrorCount > 0
                ? 'Resolve the reading-order loop before adding this source.'
                : graphLoading
                  ? 'Checking the reading graph…'
                  : (summary?.final_adopted_count ?? 0) === 0
                    ? 'Nothing is selected to add.'
                    : null)
  const commitBlocked = input.hasSavedAttempt || commitBlockedReason !== null || input.isCommitting || !preview
  const consequenceLine =
    preview && summary
      ? `${countPhraseWithArticle(preview.total_positions, 'entry', 'entries')} · ${summary.reused_existing_count} already in ComicPile · ${summary.missing_would_create_count} will be added${needsAttentionCount > 0 ? ` · ${countPhraseWithArticle(needsAttentionCount, 'needs attention', 'need attention')}` : ''}`
      : null
  return { summary, needsAttentionCount, overlapNotice, commitBlockedReason, commitBlocked, consequenceLine }
}
