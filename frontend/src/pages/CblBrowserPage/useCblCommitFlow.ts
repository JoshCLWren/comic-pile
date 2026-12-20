import axios from 'axios'
import { useEffect, useRef } from 'react'
import type { NavigateFunction } from 'react-router-dom'
import type { QueryClient } from '@tanstack/react-query'
import { useCblCommit, type Submission } from '../../hooks/useCblCommit'
import { applyCommittedCblAdoption, refreshOwnedReadingListDetail } from '../../query/cacheEffects'
import type { CBLAdoptionCommitResult, CBLAdoptionPreview } from '../../services/api-cbl-sources'
import {
  canonicalListId,
  forgetMatchingOwnedCblList,
  restoreOverlapChoices,
  saveOwnedCblList,
  type OwnedCblListLink,
} from '../../utils/cblAdoptionOwnership'
import type { useCblBrowserState } from './useCblBrowserState'

interface CommitFlowInput {
  state: ReturnType<typeof useCblBrowserState>
  deepLinkedListId: number | null
  ownedListError: unknown
  ownedListFetching: boolean
  previewData: CBLAdoptionPreview | undefined
  queryClient: QueryClient
  navigate: NavigateFunction
}

/**
 * The Add flow of the CBL browser: submit the reviewed choices, record the
 * canonical list, and keep a late result from taking over another view.
 *
 * @returns The commit mutation, its submit call, and the saved attempt.
 */
export function useCblCommitFlow({
  state, deepLinkedListId, ownedListError, ownedListFetching, previewData, queryClient, navigate,
}: CommitFlowInput) {
  const {
    ownedLink, setOwnedLink, restoredLinkRef, viewedSourceIdRef, commitMutationRef,
    setCommitMissingListId, setStaleReview, setSeriesDecisions, setEntryDecisions,
    setOverlapChoices, setConfirmOpen, commitSourceId, setCommitSourceId,
  } = state

  const finishCommit = async (committed: CBLAdoptionCommitResult, variables: Submission, stillOwner: () => boolean) => {
    if (!stillOwner()) return
    const stillViewingSource = () => stillOwner() && viewedSourceIdRef.current === variables.sourceId
    const listId = canonicalListId(committed)
    if (listId === null) {
      // A response without the canonical list identity is not a successful
      // adoption. Never navigate to the legacy compatibility plan.
      if (stillViewingSource()) setCommitMissingListId(true)
      return
    }
    const link: OwnedCblListLink = {
      sourceId: variables.sourceId,
      listId,
      listVersion: committed.list_version ?? variables.choices.list_version ?? 0,
      contentHash: variables.preview.source.content_hash,
      revisionSha: variables.preview.source.revision_sha,
    }
    saveOwnedCblList(link)
    if (stillViewingSource()) {
      setOwnedLink(link)
      restoredLinkRef.current = `${link.sourceId}:${link.listId}`
    }
    // The write is real no matter which source the view shows, so the caches
    // must learn the canonical list. Navigation still belongs to the view the
    // reader was on: Back during the awaits must not hijack it.
    await applyCommittedCblAdoption(queryClient, listId)
    if (stillViewingSource()) {
      setCommitMissingListId(false)
      navigate(`/reading-lists/${listId}`)
    }
  }

  const { mutation: commitMutation, submit, saved } = useCblCommit(
    deepLinkedListId, finishCommit,
    id => { if (viewedSourceIdRef.current === id) setStaleReview(true) },
  )

  // A failed lookup for an ended list must not clear a later adoption
  // or turn a transient error into permission to start over.
  const missingLookup = useRef<Error | null>(null)
  useEffect(() => {
    const error = ownedListError
    if (!ownedLink || ownedLink.sourceId !== deepLinkedListId || ownedListFetching
      || !axios.isAxiosError(error) || error.response?.status !== 404
      || missingLookup.current === error || saved || commitMutation.isPending) return
    missingLookup.current = error
    const replacement = forgetMatchingOwnedCblList(ownedLink)
    restoredLinkRef.current = null
    setSeriesDecisions({})
    setEntryDecisions({})
    setOverlapChoices({})
    setOwnedLink(replacement)
    setConfirmOpen(false)
    if (replacement?.listId === ownedLink.listId) {
      void refreshOwnedReadingListDetail(queryClient, ownedLink.listId)
    }
  }, [ownedLink, deepLinkedListId, ownedListError, ownedListFetching, queryClient, saved, commitMutation.isPending,
    restoredLinkRef, setSeriesDecisions, setEntryDecisions, setOverlapChoices, setOwnedLink, setConfirmOpen])

  // Restore the original checklist once on re-entry, never over later edits.
  const restoredSave = useRef<string | null>(null)
  useEffect(() => {
    if (!saved) {
      if (!commitMutation.isPending) restoredSave.current = null
      return
    }
    const identity = saved.choices.idempotency_key
    if (!identity || restoredSave.current === identity
      || previewData?.source.content_hash !== saved.preview.source.content_hash
      || previewData.source.revision_sha !== saved.preview.source.revision_sha) return
    restoredSave.current = identity
    setSeriesDecisions(saved.choices.series_decisions)
    setEntryDecisions(saved.choices.entry_decisions)
    setOverlapChoices(restoreOverlapChoices(saved.choices.overlap_decisions))
  }, [saved, previewData, commitMutation.isPending, setSeriesDecisions, setEntryDecisions, setOverlapChoices])

  // The source-change effect reads the latest mutation without reacting to its state.
  commitMutationRef.current = commitMutation

  // Discard a settled commit that belongs to a different source than the one
  // on screen: its callbacks no longer own this view, and a stale result must
  // not linger into the next Add.
  const { isPending: commitIsPending, reset: resetCommitMutation } = commitMutation
  useEffect(() => {
    if (!commitIsPending && commitSourceId !== null && commitSourceId !== deepLinkedListId) {
      resetCommitMutation()
      setCommitSourceId(null)
    }
  }, [commitSourceId, deepLinkedListId, commitIsPending, resetCommitMutation, setCommitSourceId])

  return { commitMutation, submit, saved }
}
