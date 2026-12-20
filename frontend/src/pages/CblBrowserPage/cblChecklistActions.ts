import type { CBLAdoptionPreviewEntry } from '../../services/api-cbl-sources'
import type { ReadingGraphOverlapChoiceId, ReadingGraphPreview } from '../../services/api-reading-graph'
import type { CblSeriesGroup } from '../../utils/cblAdoptionPlan'
import { unresolvedOverlaps } from '../../utils/readingGraphOverlaps'
import type { useCblBrowserState } from './useCblBrowserState'

interface ChecklistActionsInput {
  state: ReturnType<typeof useCblBrowserState>
  isCommitting: boolean
  resetCommit: () => void
  seriesGroups: CblSeriesGroup[]
  graph: ReadingGraphPreview | null
  graphCycleErrorCount: number
}

/**
 * The checklist and overlap handlers of the CBL browser. Each change to the
 * reader's choices discards a settled Add result.
 *
 * @returns The handlers the page passes to the checklist and overlap dialog.
 */
export function cblChecklistActions({
  state, isCommitting, resetCommit, seriesGroups, graph, graphCycleErrorCount,
}: ChecklistActionsInput) {
  const {
    setEntryDecisions, setSeriesDecisions, setExpandedGroups, setOverlapChoices, overlapChoices,
    graphDialogContinuesAdd, setGraphDialogContinuesAdd, setGraphDialogOpen, setConfirmOpen,
  } = state

  const chooseEntry = (entry: CBLAdoptionPreviewEntry, include: boolean) => {
    if (isCommitting) return
    setEntryDecisions((current) => ({
      ...current,
      [String(entry.cbl_entry_id)]: include,
    }))
    resetCommit()
  }

  /**
   * Include or exclude every issue of one Comic Vine volume.
   *
   * The volume decision replaces the per-issue overrides of that volume, so
   * re-checking a volume restores the issues the reader had unchecked and the
   * volume checkbox returns to its tri-state semantics.
   */
  const chooseSeriesGroup = (group: CblSeriesGroup, include: boolean) => {
    if (isCommitting) return
    setSeriesDecisions((current) => ({ ...current, [group.id]: include }))
    setEntryDecisions((current) => {
      const next = { ...current }
      for (const entry of group.entries) {
        delete next[String(entry.cbl_entry_id)]
      }
      return next
    })
    resetCommit()
  }

  const chooseAllSeries = (include: boolean) => {
    if (isCommitting) return
    setSeriesDecisions(Object.fromEntries(seriesGroups.map((series) => [series.id, include])))
    setEntryDecisions({})
    resetCommit()
  }

  const toggleGroup = (groupId: string) => {
    if (isCommitting) return
    setExpandedGroups((current) => ({ ...current, [groupId]: !current[groupId] }))
  }

  /**
   * Record one series-level answer.
   *
   * The answer is scoped to the server's exact volume pair, so it never relaxes
   * another series or a same-titled run. The next graph preview recomputes
   * every blocker from the same evaluator instead of a local guess.
   */
  const chooseOverlap = (overlapId: string, choice: ReadingGraphOverlapChoiceId) => {
    if (isCommitting) return
    setOverlapChoices((current) => ({ ...current, [overlapId]: choice }))
    resetCommit()
  }

  const reviewOverlaps = () => {
    if (isCommitting) return
    setGraphDialogContinuesAdd(false)
    setGraphDialogOpen(true)
  }

  const finishOverlapDialog = () => {
    const continuesAdd = graphDialogContinuesAdd
    setGraphDialogOpen(false)
    setGraphDialogContinuesAdd(false)
    if (continuesAdd && unresolvedOverlaps(graph, overlapChoices).length === 0 && graphCycleErrorCount === 0) {
      setConfirmOpen(true)
    }
  }

  return {
    chooseEntry, chooseSeriesGroup, chooseAllSeries, toggleGroup, chooseOverlap, reviewOverlaps,
    finishOverlapDialog,
  }
}
