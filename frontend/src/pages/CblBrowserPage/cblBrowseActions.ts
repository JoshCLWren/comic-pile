import type { FormEvent } from 'react'
import type { SetURLSearchParams } from 'react-router-dom'
import type { CBLSourceListDiscoveryItem } from '../../services/api-cbl-sources'
import type { useCblBrowserState } from './useCblBrowserState'

interface BrowseActionsInput {
  state: ReturnType<typeof useCblBrowserState>
  discover: boolean
  sharedOrders?: boolean
  folder: string
  submittedQuery: string
  page: number
  pageToken?: string
  includeMine: boolean
  isCommitting: boolean
  commitMutation: { isPending: boolean; reset: () => void }
  selectedSourceId: number | null
  refetchPreview: () => void
  setSearchParams: SetURLSearchParams
}

/**
 * The browse handlers of the CBL browser: search, folders, pages, and opening
 * one source. Each one keeps the browse position in the URL.
 *
 * @returns The handlers the page passes to its search form and results.
 */
export function cblBrowseActions({
  state, discover, sharedOrders, folder, submittedQuery, page, pageToken, includeMine, isCommitting, commitMutation,
  selectedSourceId, refetchPreview, setSearchParams,
}: BrowseActionsInput) {
  const {
    queryDraft, setQueryDraft, setCustomizing, setConfirmOpen, setSeriesDecisions, setEntryDecisions,
    setExpandedGroups, setStaleReview, setCommitMissingListId, setOverlapChoices, setGraphDialogOpen,
    setGraphDialogContinuesAdd, sourceDecisions,
  } = state

  /** Move the browser to one folder/search/page position without a preview. */
  const applyBrowseState = (next: {
    folder: string
    query: string
    page: number
    token?: string
    list?: number | null
    include?: boolean
  }) => {
    const params = new URLSearchParams()
    if (discover) params.set('view', 'discover')
    if (sharedOrders && !next.list) params.set('orders', 'shared')
    if (next.folder) params.set('folder', next.folder)
    if (next.query) params.set('q', next.query)
    if (discover && next.include) params.set('include', 'mine')
    if (next.page > 1) params.set('page', String(next.page))
    if (next.page > 1 && next.token) params.set('token', next.token)
    if (next.list) params.set('list', String(next.list))
    setSearchParams(params)
  }

  /** Clear preview-only decisions when the selected source changes. */
  const resetSelectionState = () => {
    setCustomizing(false)
    setConfirmOpen(false)
    setSeriesDecisions({})
    setEntryDecisions({})
    setExpandedGroups({})
    setStaleReview(false)
    setCommitMissingListId(false)
    setOverlapChoices({})
    setGraphDialogOpen(false)
    setGraphDialogContinuesAdd(false)
    // Only a settled mutation is safe to discard; an in-flight commit stays
    // tracked so no second Add can start while the write is still running.
    if (!commitMutation.isPending) commitMutation.reset()
  }

  const search = (event?: FormEvent) => {
    event?.preventDefault()
    if (isCommitting) return
    resetSelectionState()
    applyBrowseState({ folder, query: queryDraft.trim(), page: 1, include: includeMine })
  }

  const clearSearch = () => {
    if (isCommitting) return
    setQueryDraft('')
    resetSelectionState()
    applyBrowseState({ folder, query: '', page: 1, include: includeMine })
  }

  const toggleIncludeMine = (checked: boolean) => {
    if (isCommitting) return
    resetSelectionState()
    applyBrowseState({ folder, query: submittedQuery, page: 1, include: checked })
  }

  const openFolder = (path: string) => {
    if (isCommitting) return
    resetSelectionState()
    applyBrowseState({ folder: path, query: '', page: 1, include: includeMine })
  }

  const openPage = (nextPage: number, pageToken?: string) => {
    if (isCommitting) return
    applyBrowseState({ folder, query: submittedQuery, page: nextPage, token: pageToken, include: includeMine })
  }

  const openSource = (source: CBLSourceListDiscoveryItem) => {
    if (isCommitting) return
    resetSelectionState()
    // Restore the reader's checklist for a source they already reviewed
    // (#4014). The fetched preview re-verifies the saved content hash once it
    // arrives, so a changed source cannot silently apply stale entry overrides.
    const saved = sourceDecisions[source.id]
    if (saved) {
      setSeriesDecisions(saved.series)
      setEntryDecisions(saved.entries)
    }
    applyBrowseState({ folder, query: submittedQuery, page, token: pageToken, list: source.id, include: includeMine })
    // Re-selecting the source already on screen keeps the same URL, so ask for
    // fresh preview data explicitly instead of trusting the cached copy.
    if (selectedSourceId === source.id) refetchPreview()
  }

  return {
    applyBrowseState, resetSelectionState, search, clearSearch, toggleIncludeMine, openFolder, openPage,
    openSource,
  }
}
