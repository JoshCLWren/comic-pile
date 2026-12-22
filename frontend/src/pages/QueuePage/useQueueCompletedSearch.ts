import { useCallback, useMemo } from 'react'
import { useNavigate } from 'react-router-dom'
import { useToast } from '../../contexts/useToast'
import { invalidateAfterRecoveryUndo } from '../../query/recoveryCacheEffects'
import { queryClient } from '../../query/queryClient'
import { issuesApi } from '../../services/api-issues'
import { getApiErrorDetail } from '../../utils/apiError'
import { useCompletedThreads } from '../../hooks/useCompletedThreads'
import { useExcludedThreads } from '../../hooks/useQueue'
import { collectAllPages, MAX_ISSUE_COLLECTION_PAGES } from '../../pagination/collectAllPages'
import type { QueueBrowseFilter, ThreadListItem } from '../../types'

/** Completed/excluded rows a search may inspect, one bounded shelf page (#7620). */
export const MAX_COMPLETED_SEARCH_ROWS = 50

export interface CompletedSeriesMatch {
  id: number
  title: string
  status: 'completed'
}

export interface ExcludedSeriesMatch {
  id: number
  title: string
  status: 'excluded'
}

export interface QueueCompletedSearchResult {
  isSearching: boolean
  completedMatches: CompletedSeriesMatch[]
  excludedMatches: ExcludedSeriesMatch[]
  handleRestoreCompletedSeries: (threadId: number) => Promise<void>
  openCompletedSeries: (id: number) => void
  openExcludedSeries: (id: number) => void
}

export function useQueueCompletedSearch(
  searchQuery: string,
  browseFilter: QueueBrowseFilter = 'all',
  shelvesEnabled = true,
): QueueCompletedSearchResult {
  const { showToast } = useToast()
  const navigate = useNavigate()
  const isSearching = searchQuery.trim() !== ''
  const normalizedSearch = searchQuery.trim().toLowerCase()
  const isFiltering = browseFilter !== 'all'
  // Only a search or a browse filter renders completed/excluded matches; an
  // unfiltered Queue shows neither. Each shelf is its own `/threads` read, so
  // request them only when a match list can actually appear — opening the
  // library then stays at the one active-list read (#7620).
  const matchesNeeded = isSearching || isFiltering
  const completed = useCompletedThreads(shelvesEnabled && matchesNeeded)
  const { threads: excludedThreads } = useExcludedThreads(shelvesEnabled && matchesNeeded)

  const matchesBrowse = useCallback(
    (thread: ThreadListItem) => {
      if (browseFilter === 'unmapped') {
        return (thread.maintenance?.unmapped_issue_count ?? 0) > 0
      }
      if (browseFilter === 'missing_cover') {
        return (thread.maintenance?.missing_cover_issue_count ?? 0) > 0
      }
      if (browseFilter === 'upcoming') {
        return (thread.upcoming?.issue_count ?? 0) > 0
      }
      return true
    },
    [browseFilter],
  )
  const matchesTitle = useCallback(
    (thread: ThreadListItem) =>
      !isSearching || thread.title.toLowerCase().includes(normalizedSearch),
    [isSearching, normalizedSearch],
  )

  const completedMatches = useMemo(
    () =>
      isSearching || isFiltering
        ? (completed.threads ?? [])
            .filter((t) => matchesTitle(t) && matchesBrowse(t))
            .slice(0, MAX_COMPLETED_SEARCH_ROWS)
            .map((t) => ({ id: t.id, title: t.title, status: 'completed' as const }))
        : [],
    [completed.threads, isFiltering, isSearching, matchesBrowse, matchesTitle],
  )
  const excludedMatches = useMemo(
    () =>
      isSearching || isFiltering
        ? (excludedThreads ?? [])
            .filter((t) => matchesTitle(t) && matchesBrowse(t))
            .slice(0, MAX_COMPLETED_SEARCH_ROWS)
            .map((t) => ({ id: t.id, title: t.title, status: 'excluded' as const }))
        : [],
    [excludedThreads, isFiltering, isSearching, matchesBrowse, matchesTitle],
  )

  const handleRestoreCompletedSeries = useCallback(async (threadId: number) => {
    try {
      const collected = await collectAllPages({
        fetchPage: (token) => issuesApi.list(threadId, {
          status: 'read', page_size: 100, page_token: token ?? undefined,
        }),
        selectItems: (page) => page.issues.map((issue) => issue.id),
        selectNextToken: (page) => page.next_page_token || null,
        maxPages: MAX_ISSUE_COLLECTION_PAGES,
      })
      if (collected.stopReason === 'max-pages') {
        throw new Error('Unable to load every read issue for this series.')
      }
      const allIssues = collected.items
      if (allIssues.length === 0) {
        showToast('No read issues to restore', 'info')
        return
      }
      await issuesApi.bulkMarkUnread(allIssues)
      // Restoring read issues is an undo of committed progress: reconcile
      // Queue, Roll, History and list readers in one shared pass and announce
      // it to other tabs instead of leaving their caches stale (#6159).
      await invalidateAfterRecoveryUndo(queryClient)
      showToast('Restored series issues to unread', 'success')
    } catch (e) {
      showToast(`Failed to restore unread: ${getApiErrorDetail(e)}`, 'error')
    }
  }, [showToast])

  const openCompletedSeries = useCallback((id: number) => navigate(`/thread/${id}`), [navigate])
  const openExcludedSeries = useCallback((id: number) => navigate(`/thread/${id}`), [navigate])

  return {
    isSearching,
    completedMatches,
    excludedMatches,
    handleRestoreCompletedSeries,
    openCompletedSeries,
    openExcludedSeries,
  }
}
