import { useEffect, useMemo } from 'react'
import type { customCBLApi } from '../../services/api-custom-cbl'
import type { CBLAdoptionPreview, CBLSourceListDiscoveryItem } from '../../services/api-cbl-sources'
import {
  forgetMatchingOwnedCblList,
  parseCommittedOverlapDecisions,
  parseCommittedSelections,
  restoreCommittedChoices,
  restoreOverlapChoices,
} from '../../utils/cblAdoptionOwnership'
import { applyCblAdoptionChoices } from '../../utils/cblAdoptionPlan'
import type { useCblBrowserState } from './useCblBrowserState'

type OwnedListDetail = Awaited<ReturnType<typeof customCBLApi.get>>

interface ChoiceMemoryInput {
  state: ReturnType<typeof useCblBrowserState>
  selectedSource: CBLSourceListDiscoveryItem | null
  deepLinkedListId: number | null
  previewData: CBLAdoptionPreview | undefined
  saved: unknown
  ownedList: { data: OwnedListDetail | undefined; isError: boolean; isFetching: boolean }
}

/**
 * Keep the reader's checklist per source: save it, drop it when the source
 * content changes, and restore committed choices when the reader reopens a list.
 *
 * @returns The preview with the reader's local choices applied.
 */
export function useCblChoiceMemory({
  state, selectedSource, deepLinkedListId, previewData, saved, ownedList,
}: ChoiceMemoryInput) {
  const {
    seriesDecisions, setSeriesDecisions, entryDecisions, setEntryDecisions, setSourceDecisions,
    sourceDecisionsRef, setStaleReview, setConfirmOpen, ownedLink, setOwnedLink, restoredLinkRef,
    setOverlapChoices,
  } = state

  // Persist the reader's choices per source so returning to a reviewed source
  // restores them instead of resetting the checklist (#4014). The source's
  // content_hash is saved alongside the choices so a changed source cannot
  // silently apply stale entry overrides to new cbl_entry_id rows.
  useEffect(() => {
    if (!selectedSource) return
    if (!previewData) return
    setSourceDecisions((current) => ({
      ...current,
      [selectedSource.id]: {
        content_hash: previewData.source.content_hash,
        series: seriesDecisions,
        entries: entryDecisions,
      },
    }))
  }, [selectedSource, seriesDecisions, entryDecisions, previewData, setSourceDecisions])

  // If the source's content changed since choices were saved, the saved
  // entryDecisions no longer match the new cbl_entry_id rows. Discard the
  // stale overrides and require a fresh review before committing.
  useEffect(() => {
    if (!selectedSource || !previewData) return
    const savedChoices = sourceDecisionsRef.current[selectedSource.id]
    if (!savedChoices) return
    if (!savedChoices.content_hash || savedChoices.content_hash === previewData.source.content_hash) return
    setSourceDecisions((current) => {
      const next = { ...current }
      delete next[selectedSource.id]
      return next
    })
    setSeriesDecisions({})
    setEntryDecisions({})
    setStaleReview(true)
    setConfirmOpen(false)
  }, [selectedSource, previewData, sourceDecisionsRef, setSourceDecisions, setSeriesDecisions,
    setEntryDecisions, setStaleReview, setConfirmOpen])

  const hasChoices =
    Object.keys(seriesDecisions).length > 0 || Object.keys(entryDecisions).length > 0
  const preview = useMemo(() => {
    if (!previewData) return null
    // Project the reader's local include/exclude/skip decisions onto the server
    // preview as soon as they exist, so the "need attention" count and Add state
    // react immediately. With no local choices the server summary is already
    // authoritative and must not be re-derived here.
    return hasChoices
      ? applyCblAdoptionChoices(previewData, seriesDecisions, entryDecisions)
      : previewData
  }, [previewData, seriesDecisions, entryDecisions, hasChoices])
  /**
   * Reopen: the owned list is the authority for committed choices. Restore them
   * once, only when its stored source fingerprint still matches the preview;
   * a changed source must never silently receive another revision's overrides.
   */
  useEffect(() => {
    if (saved || !ownedLink || ownedLink.sourceId !== deepLinkedListId || ownedList.isError
      || ownedList.isFetching || !previewData || !ownedList.data) return
    const key = `${ownedLink.sourceId}:${ownedLink.listId}`
    if (restoredLinkRef.current === key) return
    restoredLinkRef.current = key
    const detail = ownedList.data
    if (
      detail.source_content_hash !== ownedLink.contentHash
      || detail.source_revision_sha !== ownedLink.revisionSha
    ) {
      const replacement = forgetMatchingOwnedCblList(ownedLink)
      setOwnedLink(replacement)
      setStaleReview(!replacement)
      setConfirmOpen(false)
      return
    }
    const restored = restoreCommittedChoices(
      previewData,
      parseCommittedSelections(detail.selections),
    )
    setSeriesDecisions(restored.series)
    setEntryDecisions(restored.entries)
    setOverlapChoices(restoreOverlapChoices(parseCommittedOverlapDecisions(detail.overlap_decisions)))
  }, [saved, ownedLink, deepLinkedListId, previewData, ownedList.data, ownedList.isError, ownedList.isFetching,
    restoredLinkRef, setOwnedLink, setStaleReview, setConfirmOpen, setSeriesDecisions, setEntryDecisions,
    setOverlapChoices])

  return preview
}
