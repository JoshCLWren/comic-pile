import type { Submission } from '../../hooks/useCblCommit'
import type { CBLAdoptionPreview, CBLSourceListDiscoveryItem } from '../../services/api-cbl-sources'
import type { ReadingGraphPreview } from '../../services/api-reading-graph'
import { overlapChoicePayload } from '../../utils/readingGraphOverlaps'
import type { useCblBrowserState } from './useCblBrowserState'

interface CommitActionsInput {
  state: ReturnType<typeof useCblBrowserState>
  selectedSource: CBLSourceListDiscoveryItem | null
  preview: CBLAdoptionPreview | null
  commitBlocked: boolean
  pendingOverlapCount: number
  graphData: ReadingGraphPreview | null
  ownedListVersion: number | null | undefined
  submit: (input?: Submission) => void
}

/**
 * The Add handlers of the CBL browser: open the confirm step, then submit the
 * reviewed choices once the reader confirms.
 *
 * @returns The handlers for the Add button and the confirm dialog.
 */
export function cblCommitActions({
  state, selectedSource, preview, commitBlocked, pendingOverlapCount, graphData, ownedListVersion, submit,
}: CommitActionsInput) {
  const {
    setGraphDialogContinuesAdd, setGraphDialogOpen, setConfirmOpen, setCommitMissingListId,
    setCommitSourceId, seriesDecisions, entryDecisions, ownedLink, overlapChoices,
  } = state

  const openConfirm = () => {
    if (!selectedSource || !preview || commitBlocked) return
    if (pendingOverlapCount > 0) {
      setGraphDialogContinuesAdd(true)
      setGraphDialogOpen(true)
      return
    }
    setConfirmOpen(true)
  }

  const confirmCommit = () => {
    if (!selectedSource || !preview || commitBlocked || pendingOverlapCount > 0) return
    setConfirmOpen(false)
    setCommitMissingListId(false)
    setCommitSourceId(selectedSource.id)
    submit({
      sourceId: selectedSource.id,
      preview,
      choices: {
        series_decisions: seriesDecisions,
        entry_decisions: entryDecisions,
        overlap_decisions: ownedLink ? [] : overlapChoicePayload(graphData, overlapChoices),
        list_version: ownedListVersion ?? ownedLink?.listVersion ?? null,
        idempotency_key: `${selectedSource.id}:${globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${preview.source.content_hash}`}`,
      },
    })
  }

  return { openConfirm, confirmCommit }
}
